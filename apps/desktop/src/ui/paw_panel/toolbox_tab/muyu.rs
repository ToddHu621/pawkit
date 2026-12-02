//! 子工具 ⑥：禅意双栏电子敲木鱼（左全区可点木鱼舞台 + 右功德统计与双列快捷控制 + 胶囊功德药丸）。

use super::super::assistant_tabs::{fit_single_line_galley, mix_tint};
use super::super::*;
use super::capsule::{CapsuleToolboxPill, CapsuleToolboxTone};
use super::icons::{paint_muyu_app_icon, paint_speaker_glyph};
use super::ios_ui::{
    ios_divider_color, ios_group_fill, ios_mini_switch, ios_well_fill, paint_ios_group_card,
    paint_ios_inset_divider, IOS_GREEN, IOS_ORANGE,
};
use super::muyu_artwork::paint_muyu_stage_artwork;
use super::registry::{LauncherBadge, ToolboxToolModule};
use super::{ToolboxSubview, ToolboxUiState};
use crate::assist::toolbox_data::{play_muyu_knock_async, ToolboxTool};
use crate::ui::theme::{linear_scale_alpha, tfont, tfont_w, Surface, TypeRole, Weight};
use chrono::{DateTime, Local, NaiveDate};
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

/// 敲木鱼飘升淡出字幕粒子（如「功德 +1」）。
#[derive(Clone, Debug)]
pub(super) struct MuyuFloatParticle {
    pub(super) born_at: Instant,
    pub(super) text: String,
    pub(super) offset_x: f32,
}

pub(super) struct MuyuTool;

impl ToolboxToolModule for MuyuTool {
    fn tool(&self) -> ToolboxTool {
        ToolboxTool::Muyu
    }

    fn header_title(&self, _state: &ToolboxUiState) -> &'static str {
        "敲木鱼"
    }

    fn on_uninstall(&self, state: &mut ToolboxUiState) {
        state.muyu_auto_enabled = false;
        state.muyu_last_auto_knock = None;
    }

    fn launcher_badge(&self, state: &ToolboxUiState, _settings: &Settings) -> LauncherBadge {
        if state.muyu_auto_enabled {
            LauncherBadge::Dot(IOS_GREEN)
        } else {
            LauncherBadge::None
        }
    }

    fn paint_app_icon(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        skin: &DesktopSkinPalette,
        hovered: bool,
        dimmed: bool,
        s: f32,
    ) {
        paint_muyu_app_icon(painter, rect, skin, hovered, dimmed, s);
    }

    fn render_body(
        &self,
        state: &mut ToolboxUiState,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        accent: Color32,
        skin: &DesktopSkinPalette,
        s: f32,
        _out: &mut PawFrameOutput,
    ) -> bool {
        render_toolbox_muyu(state, ui, body.now.date_naive(), accent, skin, s);
        false
    }

    fn next_repaint_wait(
        &self,
        state: &mut ToolboxUiState,
        _body: &PawPanelBodyData<'_>,
    ) -> Option<Duration> {
        if state.subview == ToolboxSubview::Tool(ToolboxTool::Muyu) {
            let now_inst = Instant::now();
            state
                .muyu_particles
                .retain(|p| now_inst.saturating_duration_since(p.born_at) < Duration::from_millis(850));
            let has_active_anim = !state.muyu_particles.is_empty()
                || state.muyu_last_knock.is_some_and(|t| {
                    now_inst.saturating_duration_since(t) < Duration::from_millis(220)
                });
            if has_active_anim {
                Some(Duration::from_millis(16))
            } else if state.muyu_auto_enabled {
                let interval_ms = u64::from(state.store.muyu.auto_interval_ms.clamp(150, 10_000));
                let remaining_ms = state
                    .muyu_last_auto_knock
                    .map_or(16, |last| {
                        interval_ms.saturating_sub(
                            now_inst.saturating_duration_since(last).as_millis() as u64,
                        )
                    })
                    .clamp(16, interval_ms);
                Some(Duration::from_millis(remaining_ms))
            } else {
                None
            }
        } else {
            if !state.muyu_auto_enabled {
                state.muyu_last_auto_knock = None;
            }
            None
        }
    }

    fn capsule_priority(&self) -> u8 {
        30
    }

    fn capsule_pill(
        &self,
        state: &ToolboxUiState,
        now: DateTime<Local>,
    ) -> Option<CapsuleToolboxPill> {
        if !state.store.muyu.show_in_capsule {
            return None;
        }
        let today_key = now.format("%Y-%m-%d").to_string();
        let today_count = if state.store.muyu.today_date == today_key {
            state.store.muyu.today_count
        } else {
            0
        };
        Some(CapsuleToolboxPill {
            tool: ToolboxTool::Muyu,
            text: today_count.to_string(),
            tone: CapsuleToolboxTone::Sandalwood,
        })
    }

    fn paint_capsule_glyph(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        color: Color32,
        s: f32,
    ) {
        let fc = Pos2::new(center.x, center.y + 0.3 * s);
        let rx = size * 0.45;
        let ry = size * 0.36;
        let mut body_pts = Vec::with_capacity(16);
        for i in 0..16 {
            let a = (i as f32 / 16.0) * TAU;
            let ca = a.cos();
            let sa = a.sin();
            let top_taper = 1.0 - 0.06 * (-sa).max(0.0);
            let bot_flat = if sa > 0.0 { 0.88_f32 } else { 1.0_f32 };
            body_pts.push(Pos2::new(
                fc.x + ca * rx * top_taper,
                fc.y + sa * ry * bot_flat,
            ));
        }
        painter.add(egui::Shape::convex_polygon(
            body_pts,
            linear_scale_alpha(color, 0.20),
            Stroke::new((1.05 * s).max(0.95), color),
        ));
        painter.line_segment(
            [
                Pos2::new(fc.x + 0.55 * s, fc.y + 0.35 * s),
                Pos2::new(fc.x + rx * 0.88, fc.y + 0.15 * s),
            ],
            Stroke::new((1.05 * s).max(0.95), color),
        );
        painter.circle_filled(
            Pos2::new(fc.x + 0.45 * s, fc.y + 0.35 * s),
            (1.05 * s).max(0.9),
            color,
        );
    }
}

pub(super) fn trigger_muyu_knock(state: &mut ToolboxUiState, today: NaiveDate, now_inst: Instant) {
    let count = state.store.muyu.knock(today);
    state.muyu_last_knock = Some(now_inst);
    let phrase = state.store.muyu.phrase().to_string();
    const OFFSETS: [f32; 6] = [-12.0, 9.0, -5.0, 14.0, -16.0, 4.0];
    let offset_x = OFFSETS[(count as usize) % OFFSETS.len()];
    state.muyu_particles.push(MuyuFloatParticle {
        born_at: now_inst,
        text: phrase,
        offset_x,
    });
    if state.muyu_particles.len() > 16 {
        let excess = state.muyu_particles.len() - 16;
        state.muyu_particles.drain(0..excess);
    }
    if state.store.muyu.sound_enabled {
        play_muyu_knock_async();
    }
    state.mark_dirty_now(false);
}

fn render_toolbox_muyu(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    today: NaiveDate,
    _accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let now_inst = Instant::now();
    state.store.muyu.sync_day(today);

    let mut do_knock = false;
    if state.muyu_auto_enabled {
        let interval =
            Duration::from_millis(u64::from(state.store.muyu.auto_interval_ms.clamp(150, 10_000)));
        let due = state
            .muyu_last_auto_knock
            .is_none_or(|last| now_inst.saturating_duration_since(last) >= interval);
        if due {
            state.muyu_last_auto_knock = Some(now_inst);
            do_knock = true;
        }
    } else {
        state.muyu_last_auto_knock = None;
    }

    let space_knock = !ui.ctx().wants_keyboard_input()
        && ui.ctx().memory(|m| m.focused().is_none())
        && ui.input(|i| {
            i.events.iter().any(|ev| {
                matches!(
                    ev,
                    egui::Event::Key {
                        key: egui::Key::Space,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        });
    if space_knock {
        do_knock = true;
    }

    let avail = ui.available_rect_before_wrap();
    let gap = 6.0 * s;
    let left_w = ((avail.width() - gap) * 0.46).max(116.0 * s);
    let left_card = Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
    let right_card = Rect::from_min_max(
        Pos2::new(left_card.right() + gap, avail.top()),
        avail.max,
    );

    // ── 左侧卡片（~46%）：100% 全区可点木鱼舞台，零叠加按钮 ──
    let left_bg = if skin.is_dark {
        mix_tint(
            ios_group_fill(skin),
            Color32::from_rgb(0xD9, 0x77, 0x06),
            0.08,
        )
    } else {
        Color32::from_rgb(0xFF, 0xFD, 0xF8)
    };
    let left_rim = if skin.is_dark {
        Color32::from_rgba_unmultiplied(0xF5, 0x9E, 0x0B, 34)
    } else {
        Color32::from_rgb(0xF0, 0xE4, 0xD2)
    };
    ui.painter().rect_filled(
        left_card.translate(Vec2::new(0.0, 1.0 * s)),
        12.0 * s,
        Color32::from_black_alpha(if skin.is_dark { 28 } else { 10 }),
    );
    ui.painter().rect_filled(left_card, 12.0 * s, left_bg);
    ui.painter().rect_stroke(
        left_card,
        12.0 * s,
        Stroke::new(0.85_f32, left_rim),
        StrokeKind::Inside,
    );

    let stage_resp = ui
        .interact(left_card, ui.id().with("paw_muyu_stage"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    stage_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "敲木鱼"));
    if stage_resp.clicked() {
        do_knock = true;
    }

    if do_knock {
        trigger_muyu_knock(state, today, now_inst);
    }

    let knock_elapsed_ms = state
        .muyu_last_knock
        .map(|t| now_inst.saturating_duration_since(t).as_secs_f32() * 1000.0);

    let (scale_x, scale_y, mallet_strike_t) =
        if let Some(ms) = knock_elapsed_ms.filter(|&m| m < 190.0) {
            if ms < 50.0 {
                let t = ms / 50.0;
                let ease = 1.0 - (1.0 - t) * (1.0 - t);
                (1.0 + 0.07 * ease, 1.0 - 0.12 * ease, ease)
            } else if ms < 120.0 {
                let t = (ms - 50.0) / 70.0;
                let ease = t * t * (3.0 - 2.0 * t);
                (
                    1.07 - 0.10 * ease,
                    0.88 + 0.16 * ease,
                    (1.0 - ease * 0.85).max(0.0),
                )
            } else {
                let t = ((ms - 120.0) / 70.0).clamp(0.0, 1.0);
                let ease = t * t * (3.0 - 2.0 * t);
                (0.97 + 0.03 * ease, 1.04 - 0.04 * ease, 0.15 * (1.0 - ease))
            }
        } else {
            let hov_s = if stage_resp.hovered() { 1.025_f32 } else { 1.0_f32 };
            (hov_s, hov_s, 0.0_f32)
        };

    let fc = left_card.center() + Vec2::new(-3.0 * s, 4.0 * s);
    let stage_painter = ui.painter().with_clip_rect(left_card);

    let pulse = knock_elapsed_ms
        .map_or(0.0_f32, |ms| (1.0 - (ms / 340.0).clamp(0.0, 1.0)).powi(2));
    for (rad_mul, base_a, boost_a) in [
        (43.0_f32, 12.0_f32, 20.0_f32),
        (31.0_f32, if skin.is_dark { 17.0_f32 } else { 15.0_f32 }, 24.0_f32),
        (20.0_f32, if skin.is_dark { 22.0_f32 } else { 18.0_f32 }, 28.0_f32),
    ] {
        let a = (base_a + boost_a * pulse).round() as u8;
        stage_painter.circle_filled(
            fc,
            rad_mul * s,
            Color32::from_rgba_unmultiplied(0xF5, 0xB8, 0x41, a),
        );
    }

    if let Some(ms) = knock_elapsed_ms.filter(|&m| m < 360.0) {
        let p = (ms / 360.0).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - p) * (1.0 - p);
        let ring_r = (21.0 + 30.0 * ease) * s;
        let ring_alpha =
            ((1.0 - p) * (1.0 - p) * if skin.is_dark { 185.0_f32 } else { 155.0_f32 }).round()
                as u8;
        stage_painter.circle_stroke(
            fc,
            ring_r,
            Stroke::new(
                (2.0 - 1.1 * p) * s,
                Color32::from_rgba_unmultiplied(0xF5, 0xB0, 0x30, ring_alpha),
            ),
        );
    }

    paint_muyu_stage_artwork(
        &stage_painter,
        fc,
        scale_x,
        scale_y,
        mallet_strike_t,
        skin,
        s,
    );

    for particle in &state.muyu_particles {
        let elapsed_ms =
            now_inst.saturating_duration_since(particle.born_at).as_secs_f32() * 1000.0;
        if elapsed_ms >= 800.0 {
            continue;
        }
        let p = (elapsed_ms / 800.0).clamp(0.0, 1.0);
        let rise_ease = 1.0 - (1.0 - p).powi(3);
        let alpha_f = if p < 0.14 {
            p / 0.14
        } else {
            (1.0 - (p - 0.14) / 0.86).powf(1.5)
        };
        let alpha = (alpha_f.clamp(0.0, 1.0) * 255.0).round() as u8;
        let base_col = if skin.is_dark {
            Color32::from_rgb(0xFD, 0xD8, 0x6A)
        } else {
            Color32::from_rgb(0xB4, 0x53, 0x09)
        };
        let col =
            Color32::from_rgba_unmultiplied(base_col.r(), base_col.g(), base_col.b(), alpha);
        let gp = stage_painter.layout_no_wrap(
            particle.text.clone(),
            tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Bold, s),
            col,
        );
        let px = fc.x + particle.offset_x * s - gp.size().x * 0.5;
        let py = fc.y - 25.0 * s - 24.0 * s * rise_ease;
        paint_crisp_galley(&stage_painter, Pos2::new(px, py), gp, col);
    }

    // ── 右侧卡片（~52%）：功德统计 + 双列禅意控制区 ──
    let today_count = state.store.muyu.today_count;
    let total_count = state.store.muyu.total_count;
    let phrase_idx = state.store.muyu.phrase_idx;
    let cur_phrase = state.store.muyu.phrase();
    let sound_on = state.store.muyu.sound_enabled;
    let auto_on = state.muyu_auto_enabled;

    paint_ios_group_card(ui.painter(), right_card, 12.0 * s, skin, s);
    let right_in = right_card.shrink2(Vec2::new(9.5 * s, 6.0 * s));

    let mut do_cycle_phrase = false;
    let mut do_toggle_auto = false;
    let mut do_toggle_sound = false;
    let mut do_reset_today = false;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_in), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        split_row(
            ui,
            13.5 * s,
            |ui| {
                let g = ui.painter().layout_no_wrap(
                    "今日功德".to_string(),
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                    skin.text_secondary,
                );
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(g.size().x, 13.5 * s), Sense::hover());
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
                    g,
                    skin.text_secondary,
                );
            },
            |ui| {
                let tot_txt = format!("累计 {total_count}");
                let g = ui.painter().layout_no_wrap(
                    tot_txt,
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_muted,
                );
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(g.size().x, 13.5 * s), Sense::hover());
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
                    g,
                    skin.text_muted,
                );
            },
        );

        let num_h = 23.0 * s;
        let (nr, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), num_h), Sense::hover());
        let count_ink = if skin.is_dark {
            Color32::from_rgb(0xFE, 0xF3, 0xC7)
        } else {
            Color32::from_rgb(0x3B, 0x23, 0x10)
        };
        let g_num = fit_single_line_galley(
            ui.painter(),
            &today_count.to_string(),
            tfont_w(Surface::Panel, TypeRole::Numeral, Weight::Bold, s),
            count_ink,
            nr.width(),
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(nr.left(), nr.center().y - g_num.mesh_bounds.center().y),
            g_num,
            count_ink,
        );

        ui.add_space(2.5 * s);
        paint_ios_inset_divider(
            ui.painter(),
            right_in.left(),
            right_in.right(),
            ui.cursor().top(),
            skin,
        );
        ui.add_space(4.5 * s);

        let ctrl_row_h = 21.0 * s;
        let mid_gap = 9.0 * s;
        let pill_r = 6.5 * s;
        let pill_rim = if skin.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 22)
        } else {
            Color32::from_rgb(0xE2, 0xE6, 0xEC)
        };
        let neutral_pill_bg = if skin.is_dark {
            ios_well_fill(skin)
        } else {
            Color32::from_rgb(0xF8, 0xF9, 0xFB)
        };

        let (row1_r, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), ctrl_row_h), Sense::hover());
        let half_w = ((row1_r.width() - mid_gap) * 0.5).max(48.0 * s);
        let r1_left = Rect::from_min_size(row1_r.min, Vec2::new(half_w, ctrl_row_h));
        let r1_right = Rect::from_min_size(
            Pos2::new(row1_r.right() - half_w, row1_r.top()),
            Vec2::new(half_w, ctrl_row_h),
        );
        let div1_x = row1_r.center().x;
        ui.painter().line_segment(
            [
                Pos2::new(div1_x, row1_r.top() + 3.5 * s),
                Pos2::new(div1_x, row1_r.bottom() - 3.5 * s),
            ],
            Stroke::new(0.85_f32, ios_divider_color(skin)),
        );

        let phrase_display = if phrase_idx == 0 {
            "每次 +1 ▾".to_string()
        } else {
            format!("{cur_phrase} ▾")
        };
        let p_btn_r =
            Rect::from_center_size(r1_left.center(), Vec2::new(r1_left.width(), 20.0 * s));
        let presp = ui
            .interact(p_btn_r, ui.id().with("paw_muyu_phrase_pill"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        presp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, cur_phrase));
        if ui.is_rect_visible(p_btn_r) {
            let bg = if presp.hovered() {
                skin.hover_fill
            } else {
                neutral_pill_bg
            };
            let fg = if presp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            };
            ui.painter().rect_filled(p_btn_r, pill_r, bg);
            ui.painter().rect_stroke(
                p_btn_r,
                pill_r,
                Stroke::new(0.8_f32, pill_rim),
                StrokeKind::Inside,
            );
            let gp = fit_single_line_galley(
                ui.painter(),
                &phrase_display,
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                fg,
                (p_btn_r.width() - 8.0 * s).max(20.0 * s),
            );
            paint_crisp_galley(
                ui.painter(),
                p_btn_r.center() - gp.mesh_bounds.center().to_vec2(),
                gp,
                fg,
            );
        }
        if presp.clicked() {
            do_cycle_phrase = true;
        }

        ui.allocate_new_ui(
            egui::UiBuilder::new()
                .max_rect(r1_right)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                let auto_fg = if auto_on {
                    skin.text_primary
                } else {
                    skin.text_secondary
                };
                let g_auto = fit_single_line_galley(
                    ui.painter(),
                    "自动敲",
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                    auto_fg,
                    (r1_right.width() - 33.0 * s).max(24.0 * s),
                );
                let lbl_w = (r1_right.width() - 29.0 * s).max(g_auto.size().x);
                let (lr, lresp) =
                    ui.allocate_exact_size(Vec2::new(lbl_w, ctrl_row_h), Sense::click());
                let lresp = lresp.on_hover_cursor(CursorIcon::PointingHand);
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        lr.left() + 1.0 * s,
                        lr.center().y - g_auto.mesh_bounds.center().y,
                    ),
                    g_auto,
                    auto_fg,
                );
                let sw_resp = ios_mini_switch(
                    ui,
                    "paw_muyu_auto_sw",
                    auto_on,
                    IOS_GREEN,
                    "自动敲",
                    skin,
                    s,
                );
                if sw_resp.clicked() || lresp.clicked() {
                    do_toggle_auto = true;
                }
            },
        );

        ui.add_space(4.5 * s);

        let (row2_r, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), ctrl_row_h), Sense::hover());
        let r2_left = Rect::from_min_size(row2_r.min, Vec2::new(half_w, ctrl_row_h));
        let r2_right = Rect::from_min_size(
            Pos2::new(row2_r.right() - half_w, row2_r.top()),
            Vec2::new(half_w, ctrl_row_h),
        );
        let div2_x = row2_r.center().x;
        ui.painter().line_segment(
            [
                Pos2::new(div2_x, row2_r.top() + 3.5 * s),
                Pos2::new(div2_x, row2_r.bottom() - 3.5 * s),
            ],
            Stroke::new(0.85_f32, ios_divider_color(skin)),
        );

        let snd_btn_r =
            Rect::from_center_size(r2_left.center(), Vec2::new(r2_left.width(), 20.0 * s));
        let snd_lbl = if sound_on { "音效 开" } else { "静音" };
        let snd_resp = ui
            .interact(snd_btn_r, ui.id().with("paw_muyu_sound_pill"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        snd_resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, true, sound_on, snd_lbl)
        });
        if ui.is_rect_visible(snd_btn_r) {
            let (bg, rim, fg) = if sound_on {
                if skin.is_dark {
                    let b = mix_tint(
                        ios_group_fill(skin),
                        IOS_ORANGE,
                        if snd_resp.hovered() { 0.34 } else { 0.26 },
                    );
                    (
                        b,
                        Color32::from_rgba_unmultiplied(0xF5, 0x9E, 0x0B, 96),
                        Color32::from_rgb(0xFC, 0xD3, 0x4D),
                    )
                } else {
                    let b = if snd_resp.hovered() {
                        Color32::from_rgb(0xFD, 0xE6, 0xA8)
                    } else {
                        Color32::from_rgb(0xFE, 0xF0, 0xC7)
                    };
                    (
                        b,
                        Color32::from_rgb(0xF5, 0xD6, 0x8A),
                        Color32::from_rgb(0x92, 0x40, 0x0E),
                    )
                }
            } else {
                let b = if snd_resp.hovered() {
                    skin.hover_fill
                } else {
                    neutral_pill_bg
                };
                let f = if snd_resp.hovered() {
                    skin.text_primary
                } else {
                    skin.text_secondary
                };
                (b, pill_rim, f)
            };
            ui.painter().rect_filled(snd_btn_r, pill_r, bg);
            ui.painter().rect_stroke(
                snd_btn_r,
                pill_r,
                Stroke::new(0.8_f32, rim),
                StrokeKind::Inside,
            );

            let icon_sz = 10.5 * s;
            let gap_ix = 4.0 * s;
            let gs = fit_single_line_galley(
                ui.painter(),
                snd_lbl,
                tfont_w(
                    Surface::Panel,
                    TypeRole::Caption,
                    if sound_on {
                        Weight::Bold
                    } else {
                        Weight::Medium
                    },
                    s,
                ),
                fg,
                (snd_btn_r.width() - icon_sz - gap_ix - 8.0 * s).max(20.0 * s),
            );
            let total_inner = icon_sz + gap_ix + gs.size().x;
            let sx = snd_btn_r.center().x - total_inner * 0.5;
            paint_speaker_glyph(
                ui.painter(),
                Pos2::new(sx + icon_sz * 0.5, snd_btn_r.center().y),
                icon_sz,
                if sound_on { 0.85 } else { 0.0 },
                !sound_on,
                fg,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    sx + icon_sz + gap_ix,
                    snd_btn_r.center().y - gs.mesh_bounds.center().y,
                ),
                gs,
                fg,
            );
        }
        if snd_resp.clicked() {
            do_toggle_sound = true;
        }

        let rst_btn_r =
            Rect::from_center_size(r2_right.center(), Vec2::new(r2_right.width(), 20.0 * s));
        let rst_resp = ui
            .interact(rst_btn_r, ui.id().with("paw_muyu_reset_pill"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        rst_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "清零"));
        if ui.is_rect_visible(rst_btn_r) {
            let bg = if rst_resp.hovered() {
                skin.hover_fill
            } else {
                neutral_pill_bg
            };
            let fg = if rst_resp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            };
            ui.painter().rect_filled(rst_btn_r, pill_r, bg);
            ui.painter().rect_stroke(
                rst_btn_r,
                pill_r,
                Stroke::new(0.8_f32, pill_rim),
                StrokeKind::Inside,
            );
            let gr = ui.painter().layout_no_wrap(
                "清零".to_string(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                fg,
            );
            paint_crisp_galley(
                ui.painter(),
                rst_btn_r.center() - gr.mesh_bounds.center().to_vec2(),
                gr,
                fg,
            );
        }
        if rst_resp.clicked() {
            do_reset_today = true;
        }
    });

    if do_cycle_phrase {
        state.store.muyu.cycle_phrase();
        state.mark_dirty_now(true);
    }
    if do_toggle_auto {
        state.muyu_auto_enabled = !state.muyu_auto_enabled;
        state.muyu_last_auto_knock = None;
    }
    if do_toggle_sound {
        state.store.muyu.sound_enabled = !state.store.muyu.sound_enabled;
        state.mark_dirty_now(true);
    }
    if do_reset_today {
        state.store.muyu.reset_today(today);
        state.mark_dirty_now(true);
    }
}
