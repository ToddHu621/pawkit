use super::*;
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{linear_premul, tfont_w};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::OnceLock;

const SUMMARY_HEIGHT: f32 = 112.0;
const HISTORY_HEIGHT: f32 = 64.0;

const WATER_CUP_EMPTY_PNG: &[u8] = include_bytes!("../../../../../resources/water-cup-empty.png");
const WATER_CUP_ASPECT: f32 = 226.0 / 320.0;

// Verified normalized (u, v) coordinates inside the 226x320 transparent water-cup-empty.png asset.
const WATER_V_FULL: f32 = 0.3955;
const WATER_V_EMPTY: f32 = 0.8832;
const WATER_U_LEFT_FULL: f32 = 0.0942;
const WATER_U_RIGHT_FULL: f32 = 0.9000;
const WATER_U_LEFT_EMPTY: f32 = 0.2623;
const WATER_U_RIGHT_EMPTY: f32 = 0.7406;

#[derive(Clone, Copy)]
pub(super) struct WaterPageTheme {
    pub(super) accent: Color32,
    pub(super) secondary: Color32,
    primary: Color32,
    track: Color32,
    divider: Color32,
    hover_bg: Color32,
    cta_bg: Color32,
    cta_hover: Color32,
    cta_ink: Color32,
    switch_on: Color32,
    switch_off: Color32,
}

pub(super) fn water_page_theme(base: DesktopSkinPalette) -> WaterPageTheme {
    let (cta_bg, cta_hover, cta_ink, switch_on, switch_off) = if base.is_dark {
        (
            Color32::from_rgb(0x8C, 0xE5, 0xBC),
            Color32::from_rgb(0x9E, 0xEC, 0xC8),
            Color32::from_rgb(0x10, 0x2B, 0x20),
            Color32::from_rgb(0x63, 0xD4, 0xA2),
            Color32::from_rgb(0x3A, 0x3E, 0x42),
        )
    } else {
        // Fresh sage-mint calibrated for >= 4.5:1 WCAG contrast with crisp white ink.
        (
            Color32::from_rgb(0x26, 0x82, 0x5F),
            Color32::from_rgb(0x1F, 0x70, 0x51),
            Color32::WHITE,
            Color32::from_rgb(0x26, 0x82, 0x5F),
            mix_rgb(base.surface, base.text_primary, 0.22),
        )
    };
    let divider = Color32::from_rgb(
        base.stage_border.r(),
        base.stage_border.g(),
        base.stage_border.b(),
    );
    WaterPageTheme {
        accent: switch_on,
        secondary: base.text_secondary,
        primary: base.text_primary,
        track: base.rail_track,
        divider,
        hover_bg: base.hover_fill,
        cta_bg,
        cta_hover,
        cta_ink,
        switch_on,
        switch_off,
    }
}

struct DecodedWaterCup {
    rgba: Vec<u8>,
    width: usize,
    height: usize,
}

fn decoded_water_cup() -> Option<&'static DecodedWaterCup> {
    static CUP: OnceLock<Option<DecodedWaterCup>> = OnceLock::new();
    CUP.get_or_init(|| {
        let img = image::load_from_memory(WATER_CUP_EMPTY_PNG).ok()?;
        let rgba = img.into_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        Some(DecodedWaterCup {
            rgba: rgba.into_raw(),
            width: w as usize,
            height: h as usize,
        })
    })
    .as_ref()
}

fn water_cup_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let tex_id = Id::new("peeko_water_cup_empty_tex");
    if let Some(handle) = ctx.data_mut(|d| d.get_temp::<TextureHandle>(tex_id)) {
        return Some(handle);
    }
    let decoded = decoded_water_cup()?;
    let img = ColorImage::from_rgba_unmultiplied([decoded.width, decoded.height], &decoded.rgba);
    let handle = ctx.load_texture("peeko_water_cup_empty", img, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(tex_id, handle.clone()));
    Some(handle)
}

fn format_with_commas(value: u32) -> String {
    let digits = value.to_string();
    let len = digits.len();
    if len <= 3 {
        return digits;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn format_water_pct(today_ml: u32, goal_ml: u32) -> String {
    let goal = f64::from(goal_ml.max(1));
    let tenths = ((f64::from(today_ml) / goal) * 1000.0).round() as u64;
    if tenths % 10 == 0 {
        format!("{}%", tenths / 10)
    } else {
        format!("{}.{}%", tenths / 10, tenths % 10)
    }
}

impl PawPanelState {
    pub(super) fn render_tab_water(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) {
        let ctx = ui.ctx().clone();
        let s = active_drawer_scale(&ctx);
        let skin = active_desktop_skin(&ctx);
        let theme = water_page_theme(skin);
        let goal = body.settings.water_goal_cups.max(1);
        let cups = body.daily.water_cups;
        let cup_ml = body.settings.water_cup_ml.max(1);
        let today_ml = cups.saturating_mul(cup_ml);
        let goal_ml = goal.saturating_mul(cup_ml);
        let enabled = body.settings.water_enabled;
        let reduce_motion = body.settings.paw_reduce_motion;
        let reached = cups >= goal;

        if self.last_water_cups.is_some_and(|last| last < goal && reached) {
            trigger_one_shot(&ctx, Id::new("peeko_panel_border_beam"), 1.15);
        }
        self.last_water_cups = Some(cups);

        let target_ratio = (cups as f32 / goal as f32).clamp(0.0, 1.0);
        let (animated_ratio, animating) = animate_count_up(
            &ctx,
            Id::new("peeko_water_ratio_cu"),
            target_ratio,
            0.36,
            reduce_motion,
        );
        out.animating |= animating;
        let fill_t = animated_ratio.clamp(0.0, 1.0);
        let visual_fill = if target_ratio > 0.0 {
            let min_visible = 0.08_f32.min(target_ratio.max(0.08));
            let ramp = (fill_t / target_ratio.max(1e-4)).clamp(0.0, 1.0);
            fill_t.max(min_visible * ramp).clamp(0.0, 1.0)
        } else {
            fill_t
        };

        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), SUMMARY_HEIGHT * s),
            Sense::hover(),
        );
        let painter = ui.painter().clone();

        let inset_x = 2.0 * s;
        let left_x = rect.left() + inset_x;
        let right_x = rect.right() - inset_x;
        let inner_w = (right_x - left_x).max(160.0 * s);
        let compact = inner_w < 332.0 * s;

        // ==================== 1. Upper Main Row ====================
        let upper_h = 82.0 * s;
        let upper_cy = rect.top() + upper_h * 0.5;

        // 1a. Left dynamic glass cup (226:320 aspect ratio)
        let cup_h = if compact { 72.0 * s } else { 78.0 * s };
        let cup_w = cup_h * WATER_CUP_ASPECT;
        let cup_rect = Rect::from_min_size(
            Pos2::new(left_x, upper_cy - cup_h * 0.5),
            Vec2::new(cup_w, cup_h),
        );
        paint_water_cup(&painter, &ctx, cup_rect, visual_fill, s);

        let cup_resp = ui
            .interact(
                cup_rect,
                ui.id().with("peeko_water_cup_history_toggle"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        cup_resp.widget_info(|| {
            let label = if self.water_beads_view {
                "收起分时饮水记录"
            } else {
                "查看分时饮水记录"
            };
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
        });
        if cup_resp.clicked() {
            self.water_beads_view = !self.water_beads_view;
            self.current_panel_size_pt = None;
            self.measured_tab_panel_h = None;
            ctx.request_repaint();
        }

        // 1b. Right CTA pill (`记一杯 +{cup_ml} mL`) + conditional `↶ 撤销本次`
        let cta_label = format!("记一杯 +{cup_ml} mL");
        let cta_base_font = tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s);
        let cta_pad_x = if compact { 10.5 * s } else { 13.5 * s };
        let cta_nat_w = painter
            .layout_no_wrap(cta_label.clone(), cta_base_font, theme.cta_ink)
            .size()
            .x
            + cta_pad_x * 2.0;
        let cta_max_w = (inner_w * 0.41).max(96.0 * s);
        let cta_w = cta_nat_w.clamp(94.0 * s, cta_max_w);
        let cta_h = 34.0 * s;
        let cta_cy = if cups > 0 {
            rect.top() + 32.5 * s
        } else {
            upper_cy
        };
        let cta_rect = Rect::from_min_size(
            Pos2::new(right_x - cta_w, cta_cy - cta_h * 0.5),
            Vec2::new(cta_w, cta_h),
        );
        if paint_water_cta_pill(ui, cta_rect, &cta_label, theme, s).clicked() {
            out.commands.push(StageCommand::DrinkWater);
        }

        if cups > 0 {
            let undo_label = "撤销本次";
            let undo_font = tfont(Surface::Panel, TypeRole::Footnote, s);
            let undo_galley_probe =
                painter.layout_no_wrap(undo_label.to_owned(), undo_font.clone(), theme.secondary);
            let icon_w = 11.0 * s;
            let icon_gap = 3.5 * s;
            let undo_content_w = icon_w + icon_gap + undo_galley_probe.size().x;
            let undo_w = (undo_content_w + 10.0 * s).min(cta_w);
            let undo_h = 18.0 * s;
            let undo_cy = rect.top() + 65.0 * s;
            let undo_rect = Rect::from_center_size(
                Pos2::new(cta_rect.center().x, undo_cy),
                Vec2::new(undo_w, undo_h),
            );
            let undo_resp = ui
                .interact(
                    undo_rect,
                    ui.id().with("peeko_water_undo_last"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            undo_resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), undo_label)
            });
            let undo_hot = undo_resp.hovered() || undo_resp.has_focus();
            if undo_hot {
                painter.rect_filled(undo_rect, undo_rect.height() * 0.5, theme.hover_bg);
            }
            let undo_ink = if undo_hot {
                theme.primary
            } else {
                theme.secondary
            };
            let undo_galley =
                painter.layout_no_wrap(undo_label.to_owned(), undo_font, undo_ink);
            let content_left = undo_rect.center().x - (icon_w + icon_gap + undo_galley.size().x) * 0.5;
            paint_undo_arrow(
                &painter,
                Pos2::new(content_left + icon_w * 0.48, undo_cy),
                s * 0.88,
                undo_ink,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(
                    content_left + icon_w + icon_gap,
                    undo_cy - undo_galley.mesh_bounds.center().y,
                ),
                undo_galley,
                undo_ink,
            );
            if undo_resp.clicked() {
                out.commands.push(StageCommand::UndoDrinkWater);
            }
        }

        // 1c. Middle Metric Stack (`今日饮水 ›` / `{today_ml} mL` / `目标 {goal_ml} mL · {pct}`)
        let cup_gap = if compact { 8.0 * s } else { 11.0 * s };
        let cta_gap = if compact { 7.0 * s } else { 10.0 * s };
        let mid_left = cup_rect.right() + cup_gap;
        let mid_right = (cta_rect.left() - cta_gap).max(mid_left + 40.0 * s);
        let mid_w = (mid_right - mid_left).max(40.0 * s);

        // Top line: clickable `今日饮水 ›`
        let title_cy = rect.top() + 15.0 * s;
        let title_font = tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s);
        let title_probe =
            painter.layout_no_wrap("今日饮水".to_owned(), title_font.clone(), theme.secondary);
        let chev_gap = 4.5 * s;
        let chev_w = 5.5 * s;
        let title_hit_w = (title_probe.size().x + chev_gap + chev_w + 6.0 * s).min(mid_w);
        let title_rect = Rect::from_min_size(
            Pos2::new(mid_left - 2.0 * s, title_cy - 9.0 * s),
            Vec2::new(title_hit_w, 18.0 * s),
        );
        let title_resp = ui
            .interact(
                title_rect,
                ui.id().with("peeko_water_today_settings"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        title_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "今日饮水")
        });
        let title_ink = if title_resp.hovered() || title_resp.has_focus() {
            theme.primary
        } else {
            theme.secondary
        };
        let title_galley = painter.layout_no_wrap("今日饮水".to_owned(), title_font, title_ink);
        let title_text_w = title_galley.size().x;
        paint_crisp_galley(
            &painter,
            Pos2::new(mid_left, title_cy - title_galley.mesh_bounds.center().y),
            title_galley,
            title_ink,
        );
        paint_tiny_chevron_right(
            &painter,
            Pos2::new(mid_left + title_text_w + chev_gap + 1.5 * s, title_cy),
            5.2 * s,
            title_ink,
        );
        if title_resp.clicked() {
            out.commands
                .push(StageCommand::OpenSettingsSection(SettingsSection::Hydration));
        }

        // Middle line: bold `{today_ml} mL`
        let hero_cy = rect.top() + 42.0 * s;
        let hero_text = format!("{} mL", format_with_commas(today_ml));
        let mut hero_font = tfont_w(Surface::Panel, TypeRole::Display, Weight::Bold, s);
        let mut hero_galley =
            painter.layout_no_wrap(hero_text.clone(), hero_font.clone(), theme.primary);
        if hero_galley.size().x > mid_w {
            hero_font.size *= (mid_w / hero_galley.size().x).clamp(0.45, 1.0);
            hero_galley = painter.layout_no_wrap(hero_text, hero_font, theme.primary);
        }
        paint_crisp_galley(
            &painter,
            Pos2::new(mid_left, hero_cy - hero_galley.mesh_bounds.center().y),
            hero_galley,
            theme.primary,
        );

        // Bottom line: muted `目标 {goal_ml} mL · {pct}`
        let goal_cy = rect.top() + 67.0 * s;
        let goal_text = format!(
            "目标 {} mL · {}",
            format_with_commas(goal_ml),
            format_water_pct(today_ml, goal_ml),
        );
        let mut goal_font = tfont(Surface::Panel, TypeRole::Footnote, s);
        let mut goal_galley =
            painter.layout_no_wrap(goal_text.clone(), goal_font.clone(), theme.secondary);
        if goal_galley.size().x > mid_w {
            goal_font.size *= (mid_w / goal_galley.size().x).clamp(0.60, 1.0);
            goal_galley = painter.layout_no_wrap(goal_text, goal_font, theme.secondary);
        }
        paint_crisp_galley(
            &painter,
            Pos2::new(mid_left, goal_cy - goal_galley.mesh_bounds.center().y),
            goal_galley,
            theme.secondary,
        );

        // ==================== 2. Horizontal Hairline Divider ====================
        let ppp = ctx.pixels_per_point().max(0.5);
        let sep_y = ((rect.top() + 83.5 * s) * ppp).round() / ppp;
        painter.line_segment(
            [Pos2::new(left_x, sep_y), Pos2::new(right_x, sep_y)],
            Stroke::new(1.0_f32, theme.divider),
        );

        // ==================== 3. Compact Bottom Footer Row ====================
        let footer_cy = rect.top() + 98.5 * s;

        // 3a. Left: Alarm clock icon + `定时提醒`
        let alarm_sz = 14.0 * s;
        let alarm_center = Pos2::new(left_x + alarm_sz * 0.5, footer_cy);
        let alarm_ink = mix_rgb(theme.secondary, theme.primary, 0.28);
        paint_alarm_clock_icon(&painter, alarm_center, alarm_sz, alarm_ink);

        let remind_galley = painter.layout_no_wrap(
            "定时提醒".to_owned(),
            tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, s),
            theme.primary,
        );
        let remind_x = left_x + alarm_sz + 6.0 * s;
        paint_crisp_galley(
            &painter,
            Pos2::new(remind_x, footer_cy - remind_galley.mesh_bounds.center().y),
            remind_galley,
            theme.primary,
        );

        // 3b. Right: pill toggle switch + clickable `每 {interval_mins} 分钟 ›`
        let switch_w = 36.0 * s;
        let switch_h = 20.0 * s;
        let switch_rect = Rect::from_min_size(
            Pos2::new(right_x - switch_w, footer_cy - switch_h * 0.5),
            Vec2::new(switch_w, switch_h),
        );
        if paint_water_toggle_switch(ui, switch_rect, enabled, reduce_motion, theme, s, out)
            .clicked()
        {
            out.commands.push(StageCommand::SetWaterEnabled(!enabled));
        }

        let interval_text = format!("每 {} 分钟", body.settings.water_interval_mins);
        let interval_font = tfont(Surface::Panel, TypeRole::Callout, s);
        let interval_probe =
            painter.layout_no_wrap(interval_text.clone(), interval_font.clone(), theme.secondary);
        let interval_chev_gap = 4.5 * s;
        let interval_chev_w = 5.5 * s;
        let interval_w = interval_probe.size().x + interval_chev_gap + interval_chev_w + 6.0 * s;
        let interval_rect = Rect::from_min_size(
            Pos2::new(switch_rect.left() - 8.0 * s - interval_w, footer_cy - 10.0 * s),
            Vec2::new(interval_w, 20.0 * s),
        );
        let interval_resp = ui
            .interact(
                interval_rect,
                ui.id().with("peeko_water_interval_settings"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        interval_resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                ui.is_enabled(),
                interval_text.as_str(),
            )
        });
        let interval_ink = if interval_resp.hovered() || interval_resp.has_focus() {
            theme.primary
        } else {
            theme.secondary
        };
        let interval_galley =
            painter.layout_no_wrap(interval_text, interval_font, interval_ink);
        let interval_text_x = interval_rect.left() + 3.0 * s;
        let interval_text_w = interval_galley.size().x;
        paint_crisp_galley(
            &painter,
            Pos2::new(
                interval_text_x,
                footer_cy - interval_galley.mesh_bounds.center().y,
            ),
            interval_galley,
            interval_ink,
        );
        paint_tiny_chevron_right(
            &painter,
            Pos2::new(
                interval_text_x + interval_text_w + interval_chev_gap + 1.5 * s,
                footer_cy,
            ),
            5.2 * s,
            interval_ink,
        );
        if interval_resp.clicked() {
            out.commands
                .push(StageCommand::OpenSettingsSection(SettingsSection::Hydration));
        }

        if self.water_beads_view {
            paint_water_history(ui, &body.daily.water_hours, theme, s);
        }
    }
}

fn ellipse_polygon(center: Pos2, rx: f32, ry: f32, segments: usize) -> Vec<Pos2> {
    let n = segments.max(12);
    (0..n)
        .map(|i| {
            let a = TAU * (i as f32 / n as f32);
            Pos2::new(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect()
}

fn water_wall_u(v: f32) -> (f32, f32) {
    let k = ((v - WATER_V_FULL) / (WATER_V_EMPTY - WATER_V_FULL)).clamp(0.0, 1.0);
    let u_l = WATER_U_LEFT_FULL + (WATER_U_LEFT_EMPTY - WATER_U_LEFT_FULL) * k;
    let u_r = WATER_U_RIGHT_FULL + (WATER_U_RIGHT_EMPTY - WATER_U_RIGHT_FULL) * k;
    (u_l, u_r)
}

fn paint_water_cup(
    painter: &egui::Painter,
    ctx: &egui::Context,
    cup_rect: Rect,
    fill_t: f32,
    s: f32,
) {
    const IMG_W: f32 = 226.0;
    const IMG_H: f32 = 320.0;
    const STRAW_X0_PX: f32 = 8.2;
    const STRAW_SLOPE_DX_DY: f32 = 0.495;
    const STRAW_HALF_W_PX: f32 = 6.7;
    const STRAW_Y_START_PX: f32 = 158.0; // slightly overlaps baked PNG straw end (y = 163) for zero seam
    const STRAW_Y_END_PX: f32 = 280.0;   // v = 0.875, rests gently near bottom inner curve of the cup

    let uv = |u: f32, v: f32| -> Pos2 {
        Pos2::new(
            cup_rect.left() + cup_rect.width() * u,
            cup_rect.top() + cup_rect.height() * v,
        )
    };
    let straw_pt = |y_px: f32, side_frac: f32| -> Pos2 {
        let x_px = STRAW_X0_PX + STRAW_SLOPE_DX_DY * y_px + side_frac * STRAW_HALF_W_PX;
        uv(x_px / IMG_W, y_px / IMG_H)
    };
    let ink_outline = Color32::from_rgb(28, 36, 44);

    // 1. Crisp white glass interior backing + subtle base depth & left rim sheen.
    let glass_bg = Color32::from_rgb(248, 251, 253);
    let rim_pts = ellipse_polygon(
        uv(0.50, 0.285),
        cup_rect.width() * 0.445,
        cup_rect.height() * 0.065,
        32,
    );
    painter.add(egui::Shape::convex_polygon(rim_pts, glass_bg, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(
        vec![
            uv(0.0623, 0.3186),
            uv(0.9348, 0.3186),
            uv(0.7609, 0.9098),
            uv(0.2449, 0.9098),
        ],
        glass_bg,
        Stroke::NONE,
    ));
    let base_pts = ellipse_polygon(
        uv(0.503, 0.925),
        cup_rect.width() * 0.258,
        cup_rect.height() * 0.036,
        24,
    );
    painter.add(egui::Shape::convex_polygon(base_pts, glass_bg, Stroke::NONE));
    let base_glow_pts = ellipse_polygon(
        uv(0.503, 0.916),
        cup_rect.width() * 0.225,
        cup_rect.height() * 0.024,
        20,
    );
    painter.add(egui::Shape::convex_polygon(
        base_glow_pts,
        linear_premul(Color32::from_rgb(198, 224, 240), 0.34),
        Stroke::NONE,
    ));

    // 2. Seamless candy-striped straw continuation extending down to the bottom floor of the cup.
    {
        let lavender = Color32::from_rgb(229, 184, 244); // #E5B8F4
        let sky_blue = Color32::from_rgb(156, 224, 250); // #9CE0FA
        let bands: [(f32, f32, Color32); 5] = [
            (STRAW_Y_START_PX, 186.0, lavender),
            (186.0, 214.0, sky_blue),
            (214.0, 242.0, lavender),
            (242.0, 270.0, sky_blue),
            (270.0, STRAW_Y_END_PX, lavender),
        ];
        let tilt = 2.0_f32;
        for &(y0, y1, color) in &bands {
            let y0_l = if y0 <= STRAW_Y_START_PX + 0.5 { y0 } else { (y0 - tilt).max(STRAW_Y_START_PX) };
            let y0_r = if y0 <= STRAW_Y_START_PX + 0.5 { y0 + tilt } else { (y0 + tilt).min(STRAW_Y_END_PX) };
            let y1_l = if y1 >= STRAW_Y_END_PX - 0.5 { STRAW_Y_END_PX } else { (y1 - tilt).max(STRAW_Y_START_PX) };
            let y1_r = if y1 >= STRAW_Y_END_PX - 0.5 { STRAW_Y_END_PX } else { (y1 + tilt).min(STRAW_Y_END_PX) };
            painter.add(egui::Shape::convex_polygon(
                vec![
                    straw_pt(y0_l, -1.0),
                    straw_pt(y0_r, 1.0),
                    straw_pt(y1_r, 1.0),
                    straw_pt(y1_l, -1.0),
                ],
                color,
                Stroke::NONE,
            ));
        }

        // Crisp cylindrical white candy highlight streak running down the left-center of the straw.
        painter.add(egui::Shape::convex_polygon(
            vec![
                straw_pt(STRAW_Y_START_PX + 1.0, -0.56),
                straw_pt(STRAW_Y_START_PX + 1.5, -0.14),
                straw_pt(STRAW_Y_END_PX - 1.0, -0.14),
                straw_pt(STRAW_Y_END_PX - 1.0, -0.56),
            ],
            linear_premul(Color32::WHITE, 0.58),
            Stroke::NONE,
        ));

        // Diagonal stripe divider seams matching the baked upper straw cadence.
        let seam_stroke = Stroke::new((0.85 * s).max(0.75), ink_outline);
        for seam_y in [186.0_f32, 214.0, 242.0, 270.0] {
            painter.line_segment(
                [straw_pt(seam_y - tilt, -1.0), straw_pt(seam_y + tilt, 1.0)],
                seam_stroke,
            );
        }

        // Subtle oval straw opening resting cleanly on the bottom inner cup floor.
        let tip_rx = (STRAW_HALF_W_PX / IMG_W) * cup_rect.width();
        let tip_ry = (tip_rx * 0.42).max(1.0 * s);
        let tip_pts = ellipse_polygon(straw_pt(STRAW_Y_END_PX, 0.0), tip_rx, tip_ry, 18);
        painter.add(egui::Shape::convex_polygon(
            tip_pts,
            Color32::from_rgb(230, 236, 244),
            Stroke::new((0.95 * s).max(0.80), ink_outline),
        ));

        // Crisp dark ink side outlines along the continuation straw.
        let wall_w = ((1.9 / IMG_W) * cup_rect.width()).max(0.95 * s);
        let wall_stroke = Stroke::new(wall_w, ink_outline);
        painter.line_segment(
            [straw_pt(STRAW_Y_START_PX + 1.0, -1.0), straw_pt(STRAW_Y_END_PX, -1.0)],
            wall_stroke,
        );
        painter.line_segment(
            [straw_pt(STRAW_Y_START_PX + 2.0, 1.0), straw_pt(STRAW_Y_END_PX, 1.0)],
            wall_stroke,
        );
    }

    // 3. Dynamic translucent sky-cyan water body (revealing submerged straw) + meniscus + bubbles.
    let v_top = WATER_V_EMPTY + (WATER_V_FULL - WATER_V_EMPTY) * fill_t.clamp(0.0, 1.0);
    if fill_t > 0.01 {
        let (u_l_top, u_r_top) = water_wall_u(v_top);
        let water_fill = linear_premul(Color32::from_rgb(104, 218, 252), 0.72);
        let water_depth_tint = linear_premul(Color32::from_rgb(74, 192, 236), 0.20);
        let meniscus_fill = linear_premul(Color32::from_rgb(184, 243, 255), 0.84);

        painter.add(egui::Shape::convex_polygon(
            vec![
                uv(u_l_top, v_top),
                uv(u_r_top, v_top),
                uv(WATER_U_RIGHT_EMPTY, WATER_V_EMPTY),
                uv(WATER_U_LEFT_EMPTY, WATER_V_EMPTY),
            ],
            water_fill,
            Stroke::NONE,
        ));

        // Subtle lower-band depth tint for liquid richness.
        let v_mid = v_top + (WATER_V_EMPTY - v_top) * 0.62;
        if WATER_V_EMPTY - v_mid > 0.02 {
            let (u_l_mid, u_r_mid) = water_wall_u(v_mid);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    uv(u_l_mid, v_mid),
                    uv(u_r_mid, v_mid),
                    uv(WATER_U_RIGHT_EMPTY, WATER_V_EMPTY),
                    uv(WATER_U_LEFT_EMPTY, WATER_V_EMPTY),
                ],
                water_depth_tint,
                Stroke::NONE,
            ));
        }

        let bot_half_w = (WATER_U_RIGHT_EMPTY - WATER_U_LEFT_EMPTY) * 0.5 * cup_rect.width();
        let bot_ry = (bot_half_w * 0.16).clamp(1.6 * s, 3.6 * s);
        let bot_water_pts = ellipse_polygon(
            uv((WATER_U_LEFT_EMPTY + WATER_U_RIGHT_EMPTY) * 0.5, WATER_V_EMPTY),
            bot_half_w,
            bot_ry,
            24,
        );
        painter.add(egui::Shape::convex_polygon(
            bot_water_pts,
            water_fill,
            Stroke::NONE,
        ));

        let top_half_w = (u_r_top - u_l_top) * 0.5 * cup_rect.width();
        let top_ry = (top_half_w * 0.14).clamp(2.2 * s, 5.5 * s);
        let top_center = uv((u_l_top + u_r_top) * 0.5, v_top);
        let meniscus_pts = ellipse_polygon(top_center, top_half_w, top_ry, 28);
        painter.add(egui::Shape::convex_polygon(
            meniscus_pts,
            meniscus_fill,
            Stroke::new((0.95 * s).max(0.85), ink_outline),
        ));
        // Soft glossy highlight strip inside the meniscus surface.
        let shine_pts = ellipse_polygon(
            Pos2::new(top_center.x - top_half_w * 0.16, top_center.y - top_ry * 0.12),
            top_half_w * 0.42,
            (top_ry * 0.34).max(0.8 * s),
            16,
        );
        painter.add(egui::Shape::convex_polygon(
            shine_pts,
            linear_premul(Color32::WHITE, 0.52),
            Stroke::NONE,
        ));

        // 2-3 cute white bubbles with dark ink outline safely inside the water band.
        let y_min = top_center.y + top_ry + 0.9 * s;
        let y_max = uv(0.5, WATER_V_EMPTY).y + bot_ry * 0.35;
        let band_h = y_max - y_min;
        if band_h > 2.2 * s {
            let bubble_stroke = Stroke::new((0.85 * s).max(0.75), ink_outline);
            let specs: &[(f32, f32, f32)] = if band_h >= 15.0 * s {
                &[(0.34, 0.30, 2.2), (0.64, 0.62, 1.75), (0.45, 0.84, 1.35)]
            } else if band_h >= 6.5 * s {
                &[(0.36, 0.42, 1.75), (0.64, 0.66, 1.3)]
            } else {
                &[(0.38, 0.50, 1.3), (0.63, 0.56, 1.0)]
            };
            for &(u_frac, y_frac, raw_r) in specs {
                let r = (raw_r * s).min(band_h * 0.44).max(0.95 * s);
                let by = (y_min + band_h * y_frac).clamp(y_min + r, y_max - r);
                let bv = ((by - cup_rect.top()) / cup_rect.height()).clamp(WATER_V_FULL, WATER_V_EMPTY);
                let (wl, wr) = water_wall_u(bv);
                let wall_left = cup_rect.left() + cup_rect.width() * wl + r + 1.8 * s;
                let wall_right = cup_rect.left() + cup_rect.width() * wr - r - 1.8 * s;
                if wall_right > wall_left {
                    let bx = wall_left + (wall_right - wall_left) * u_frac;
                    let center = Pos2::new(bx, by);
                    painter.circle_filled(center, r, Color32::WHITE);
                    painter.circle_stroke(center, r, bubble_stroke);
                }
            }
        }
    }

    // 4. Hand-drawn glass ink outline, shading, rim & upper striped straw PNG cleanly on top.
    if let Some(tex) = water_cup_texture(ctx) {
        painter.image(
            tex.id(),
            cup_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    // 5. When water rises above the baked PNG straw cutoff (v < 0.512), apply a matching
    //    submerged water wash over the immersed upper straw + front meniscus contact line
    //    so there is zero brightness discontinuity across the whole straw length.
    if fill_t > 0.01 && v_top < 0.512 {
        let y_top_px = (v_top * IMG_H).max(WATER_V_FULL * IMG_H);
        let y_cut_px = 163.8_f32;
        if y_cut_px > y_top_px + 0.5 {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    straw_pt(y_top_px, -1.08),
                    straw_pt(y_top_px, 1.08),
                    straw_pt(y_cut_px, 1.08),
                    straw_pt(y_cut_px, -1.08),
                ],
                linear_premul(Color32::from_rgb(104, 218, 252), 0.54),
                Stroke::NONE,
            ));
            painter.line_segment(
                [straw_pt(y_top_px, -1.12), straw_pt(y_top_px, 1.12)],
                Stroke::new((0.95 * s).max(0.85), ink_outline),
            );
        }
    }

    // Subtle glass rim reflection polish near the top-left rim edge.
    painter.line_segment(
        [uv(0.145, 0.278), uv(0.320, 0.258)],
        Stroke::new((1.1 * s).max(0.9), linear_premul(Color32::WHITE, 0.65)),
    );
}

fn paint_water_cta_pill(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    theme: WaterPageTheme,
    s: f32,
) -> egui::Response {
    let response = ui
        .interact(
            rect,
            ui.id().with("peeko_water_drink_cta"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });

    let pressed = response.is_pointer_button_down_on();
    let hovered = response.hovered() || response.has_focus();
    let draw = if pressed { rect.shrink(0.5 * s) } else { rect };
    let fill = if pressed {
        mix_rgb(theme.cta_hover, theme.cta_ink, 0.06)
    } else if hovered {
        theme.cta_hover
    } else {
        theme.cta_bg
    };
    let opaque_fill = Color32::from_rgb(fill.r(), fill.g(), fill.b());
    let painter = ui.painter().with_clip_rect(draw);
    // Zero outer stroke (Stroke::NONE) on solid primary CTA pill.
    painter.rect_filled(draw, draw.height() * 0.5, opaque_fill);

    let mut font = tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s);
    let mut galley = painter.layout_no_wrap(label.to_owned(), font.clone(), theme.cta_ink);
    let max_text_w = (draw.width() - 12.0 * s).max(16.0 * s);
    if galley.size().x > max_text_w {
        font.size *= (max_text_w / galley.size().x).clamp(0.55, 1.0);
        galley = painter.layout_no_wrap(label.to_owned(), font, theme.cta_ink);
    }
    paint_crisp_galley(
        &painter,
        draw.center() - galley.mesh_bounds.center().to_vec2(),
        galley,
        theme.cta_ink,
    );
    response
}

fn paint_water_toggle_switch(
    ui: &mut egui::Ui,
    rect: Rect,
    enabled: bool,
    reduce_motion: bool,
    theme: WaterPageTheme,
    s: f32,
    out: &mut PawFrameOutput,
) -> egui::Response {
    let id = ui.id().with("peeko_water_remind_switch");
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), enabled, "定时提醒")
    });

    let anim_secs = if reduce_motion { 0.0 } else { 0.16 };
    let on_t = ui.ctx().animate_bool_with_time(id.with("on"), enabled, anim_secs);
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hv"), response.hovered(), if reduce_motion { 0.0 } else { 0.10 });
    if (on_t - f32::from(u8::from(enabled))).abs() > 0.005 {
        out.animating = true;
    }

    let base_track = mix_rgb(theme.switch_off, theme.switch_on, on_t);
    let track_fill = mix_rgb(base_track, Color32::WHITE, hover_t * 0.08);
    let painter = ui.painter();
    painter.rect_filled(rect, rect.height() * 0.5, track_fill);

    let thumb_r = if response.is_pointer_button_down_on() {
        8.0 * s
    } else {
        7.6 * s
    };
    let margin = rect.height() * 0.5;
    let kx = egui::lerp((rect.left() + margin)..=(rect.right() - margin), on_t);
    let ky = rect.center().y;
    painter.circle_filled(
        Pos2::new(kx, ky + 0.6 * s),
        thumb_r + 0.3 * s,
        Color32::from_black_alpha(30),
    );
    painter.circle_filled(Pos2::new(kx, ky), thumb_r, Color32::WHITE);
    response
}

fn paint_alarm_clock_icon(painter: &egui::Painter, center: Pos2, size: f32, ink: Color32) {
    let u = size / 14.0;
    let dial_c = center + Vec2::new(0.0, 0.7 * u);
    let r = 4.6 * u;
    let stroke = Stroke::new((1.25 * u).max(1.0), ink);

    painter.circle_stroke(dial_c, r, stroke);

    // Two minimalist alarm bell ears at top-left and top-right.
    for (a0, a1) in [(-PI * 0.86, -PI * 0.60), (-PI * 0.40, -PI * 0.14)] {
        let ear_r = r + 1.85 * u;
        let pts: Vec<Pos2> = (0..=6)
            .map(|i| {
                let a = a0 + (a1 - a0) * (i as f32 / 6.0);
                dial_c + Vec2::new(ear_r * a.cos(), ear_r * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, stroke));
    }

    // Two tiny legs at bottom-left and bottom-right.
    for angle in [FRAC_PI_2 + 0.65, FRAC_PI_2 - 0.65] {
        let dir = Vec2::new(angle.cos(), angle.sin());
        painter.line_segment(
            [dial_c + dir * (r - 0.1 * u), dial_c + dir * (r + 1.45 * u)],
            Stroke::new((1.2 * u).max(1.0), ink),
        );
    }

    // Crisp clock hands pointing to ~12:20.
    painter.add(egui::Shape::line(
        vec![
            dial_c + Vec2::new(0.0, -2.5 * u),
            dial_c,
            dial_c + Vec2::new(2.0 * u, 1.15 * u),
        ],
        Stroke::new((1.15 * u).max(0.95), ink),
    ));
}

fn paint_tiny_chevron_right(painter: &egui::Painter, center: Pos2, size: f32, ink: Color32) {
    let half_h = size * 0.5;
    let half_w = size * 0.30;
    painter.add(egui::Shape::line(
        vec![
            Pos2::new(center.x - half_w, center.y - half_h),
            Pos2::new(center.x + half_w, center.y),
            Pos2::new(center.x - half_w, center.y + half_h),
        ],
        Stroke::new((size * 0.24).clamp(1.0, 1.4), ink),
    ));
}

fn paint_undo_arrow(painter: &egui::Painter, center: Pos2, s: f32, ink: Color32) {
    let pt = |x, y| center + Vec2::new(x * s, y * s);
    let stroke = Stroke::new((1.2 * s).max(1.0), ink);
    painter.add(egui::Shape::line(
        vec![
            pt(-4.1, -1.2),
            pt(0.8, -1.2),
            pt(3.3, -0.2),
            pt(3.8, 1.5),
            pt(2.7, 3.2),
            pt(-0.4, 3.4),
        ],
        stroke,
    ));
    painter.add(egui::Shape::line(
        vec![pt(-1.6, -3.8), pt(-4.1, -1.2), pt(-1.6, 1.2)],
        stroke,
    ));
}

fn paint_water_history(ui: &mut egui::Ui, hours: &[u32; 24], theme: WaterPageTheme, s: f32) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HISTORY_HEIGHT * s),
        Sense::hover(),
    );
    let painter = ui.painter();
    painter.text(
        rect.left_top() + Vec2::new(3.0 * s, 6.0 * s),
        egui::Align2::LEFT_TOP,
        "今日分时记录",
        tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
        theme.secondary,
    );
    let counts: [u32; 12] =
        std::array::from_fn(|index| hours[index * 2].saturating_add(hours[index * 2 + 1]));
    let max = counts.iter().copied().max().unwrap_or(0).max(3) as f32;
    let bottom = rect.bottom() - 13.0 * s;
    let top = rect.top() + 22.0 * s;
    let step = rect.width() / counts.len() as f32;
    let width = 6.0 * s;
    for (index, count) in counts.into_iter().enumerate() {
        let x = rect.left() + (index as f32 + 0.5) * step;
        let bar = Rect::from_min_max(
            Pos2::new(x - width * 0.5, top),
            Pos2::new(x + width * 0.5, bottom),
        );
        painter.rect_filled(bar, width * 0.5, theme.track);
        if count > 0 {
            let height = ((bottom - top) * count as f32 / max).max(width);
            let fill = Rect::from_min_max(Pos2::new(bar.left(), bottom - height), bar.max);
            painter.rect_filled(fill, width * 0.5, theme.accent);
        }
    }
    for (fraction, label, align) in [
        (0.0, "0:00", egui::Align2::LEFT_TOP),
        (0.5, "12:00", egui::Align2::CENTER_TOP),
        (1.0, "24:00", egui::Align2::RIGHT_TOP),
    ] {
        painter.text(
            Pos2::new(rect.left() + rect.width() * fraction, bottom + 2.0 * s),
            align,
            label,
            tfont(Surface::Panel, TypeRole::Axis, s),
            theme.secondary,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DesktopSkinPreset;
    use crate::ui::theme::wcag_contrast;

    fn collect_shapes<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_shapes(child, out);
                }
            }
            other => out.push(other),
        }
    }

    struct WaterTestEnv {
        now: DateTime<Local>,
        weather: WeatherPairSnapshot,
        clip_svc: SafeClipboardService,
        bag: PawBagSummary,
    }

    impl WaterTestEnv {
        fn new() -> Self {
            let now = Local::now();
            let weather = WeatherPairSnapshot::default();
            let clip_svc = SafeClipboardService::start(false, || {});
            let bag = resolve_paw_bag_summary(
                &Settings::default(),
                now,
                0.0,
                &[],
                None,
                &[],
                None,
                true,
                true,
            );
            Self {
                now,
                weather,
                clip_svc,
                bag,
            }
        }
    }

    fn run_water_frame(
        ctx: &egui::Context,
        env: &WaterTestEnv,
        panel: &mut PawPanelState,
        settings: &Settings,
        daily: &mut DailyState,
        width: f32,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, f32, Vec<StageCommand>) {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 140.0));
        let mut used_h = 0.0_f32;
        let mut commands = Vec::new();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                set_active_drawer_scale(ctx, 1.0);
                set_desktop_skin(
                    ctx,
                    resolve_effective_desktop_skin(ctx, settings, 14 * 60, false),
                );
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let resp = ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(4.5, 3.0);
                            let body = PawPanelBodyData {
                                now: env.now,
                                settings,
                                daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &env.weather,
                                clip_svc: &env.clip_svc,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: None,
                                bag: &env.bag,
                                unreads_count: 0,
                            };
                            let mut frame_out = PawFrameOutput::default();
                            panel.render_tab_water(ui, &body, &mut frame_out);
                            commands.extend(frame_out.commands);
                        });
                        used_h = resp.response.rect.height();
                    });
            },
        );
        (out, used_h, commands)
    }

    fn click_point(
        ctx: &egui::Context,
        env: &WaterTestEnv,
        panel: &mut PawPanelState,
        settings: &Settings,
        daily: &mut DailyState,
        width: f32,
        pos: Pos2,
    ) -> Vec<StageCommand> {
        let _ = run_water_frame(
            ctx,
            env,
            panel,
            settings,
            daily,
            width,
            vec![egui::Event::PointerMoved(pos)],
        );
        let mut cmds = Vec::new();
        for pressed in [true, false] {
            let (_, _, frame_cmds) = run_water_frame(
                ctx,
                env,
                panel,
                settings,
                daily,
                width,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            cmds.extend(frame_cmds);
        }
        cmds
    }

    fn extract_labels(out: &egui::FullOutput) -> Vec<(String, Rect)> {
        let mut flat = Vec::new();
        for cs in &out.shapes {
            collect_shapes(&cs.shape, &mut flat);
        }
        flat.into_iter()
            .filter_map(|shape| match shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.galley.mesh_bounds.translate(t.pos.to_vec2()),
                )),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn water_cup_empty_png_decodes_cleanly() {
        let cup = decoded_water_cup().expect("embedded water-cup-empty.png should decode cleanly");
        assert_eq!(cup.width, 226);
        assert_eq!(cup.height, 320);
        assert_eq!(cup.rgba.len(), 226 * 320 * 4);
        assert!(
            cup.rgba.chunks_exact(4).any(|px| px[3] == 0),
            "cup PNG should preserve transparent background"
        );
        assert!(
            cup.rgba.chunks_exact(4).any(|px| px[3] == 255),
            "cup PNG should contain opaque hand-drawn ink strokes"
        );
    }

    #[test]
    fn water_format_helpers_cover_commas_and_fractional_percentages() {
        assert_eq!(format_with_commas(0), "0");
        assert_eq!(format_with_commas(250), "250");
        assert_eq!(format_with_commas(1_000), "1,000");
        assert_eq!(format_with_commas(1_250), "1,250");
        assert_eq!(format_with_commas(2_000), "2,000");

        assert_eq!(format_water_pct(0, 2_000), "0%");
        assert_eq!(format_water_pct(250, 2_000), "12.5%");
        assert_eq!(format_water_pct(500, 2_000), "25%");
        assert_eq!(format_water_pct(2_000, 2_000), "100%");
    }

    #[test]
    fn water_tab_zero_and_active_states_fit_budget_contrast_and_emit_commands() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let env = WaterTestEnv::new();

        for width in [310.0_f32, 348.0, 392.0] {
            for preset in [
                DesktopSkinPreset::ClassicBlack,
                DesktopSkinPreset::MochaNight,
                DesktopSkinPreset::FluidCloud,
                DesktopSkinPreset::WarmPorcelain,
                DesktopSkinPreset::MistMica,
                DesktopSkinPreset::SakuraMist,
                DesktopSkinPreset::LiquidGlass,
            ] {
                let skin = DesktopSkinPalette::resolve(preset, 14 * 60, preset == DesktopSkinPreset::ClassicBlack);
                let theme = water_page_theme(skin);
                assert!(
                    wcag_contrast(theme.cta_ink, theme.cta_bg) >= 4.5,
                    "skin={preset:?} CTA contrast below 4.5:1"
                );
                assert!(
                    wcag_contrast(theme.cta_ink, theme.cta_hover) >= 4.5,
                    "skin={preset:?} CTA hover contrast below 4.5:1"
                );

                let settings = Settings {
                    desktop_skin: preset,
                    paw_reduce_motion: true,
                    water_enabled: true,
                    water_goal_cups: 8,
                    water_cup_ml: 250,
                    water_interval_mins: 60,
                    ..Settings::default()
                };
                let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 120.0));

                // 1. 0 mL state: no undo action, all core labels visible & unclipped.
                let mut daily_zero = DailyState {
                    water_cups: 0,
                    ..DailyState::default()
                };
                let mut panel = PawPanelState::default();
                let (out_zero, used_h_zero, _) =
                    run_water_frame(&ctx, &env, &mut panel, &settings, &mut daily_zero, width, Vec::new());
                assert!(
                    used_h_zero <= 113.0,
                    "width={width} skin={preset:?} 0mL height {used_h_zero} exceeds 113pt budget"
                );
                let labels_zero = extract_labels(&out_zero);
                let rect_zero = |name: &str| {
                    labels_zero
                        .iter()
                        .find(|(t, _)| t == name)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("0mL missing {name:?} in {labels_zero:?}"))
                };
                for expected in [
                    "今日饮水",
                    "0 mL",
                    "目标 2,000 mL · 0%",
                    "记一杯 +250 mL",
                    "定时提醒",
                    "每 60 分钟",
                ] {
                    let r = rect_zero(expected);
                    assert!(
                        bounds.expand(2.0).contains_rect(r),
                        "0mL {expected:?} clipped at width={width} skin={preset:?}: {r:?}"
                    );
                }
                assert!(
                    !labels_zero.iter().any(|(t, _)| t == "撤销本次"),
                    "0mL state must not render 撤销本次"
                );
                assert!(
                    rect_zero("目标 2,000 mL · 0%").right() < rect_zero("记一杯 +250 mL").left(),
                    "width={width} middle goal text collides with CTA button"
                );
                assert!(
                    rect_zero("定时提醒").right() < rect_zero("每 60 分钟").left(),
                    "width={width} footer title collides with interval link"
                );

                // Verify solid CTA button has zero outer stroke, cup texture renders, and no bad rect_stroke exists.
                let mut flat_zero = Vec::new();
                for cs in &out_zero.shapes {
                    collect_shapes(&cs.shape, &mut flat_zero);
                }
                assert!(
                    flat_zero.iter().any(|s| matches!(
                        s,
                        egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default()
                    )),
                    "cup PNG overlay texture should be painted"
                );
                let cta_center = rect_zero("记一杯 +250 mL").center();
                let cta_rect_shape = flat_zero
                    .iter()
                    .find_map(|s| match s {
                        egui::Shape::Rect(r)
                            if r.fill.a() == 255
                                && (28.0..=38.0).contains(&r.rect.height())
                                && r.rect.contains(cta_center) =>
                        {
                            Some(r)
                        }
                        _ => None,
                    })
                    .expect("CTA pill rect shape should be rendered");
                assert_eq!(cta_rect_shape.stroke.width, 0.0, "CTA pill must have zero stroke");
                for s in &flat_zero {
                    if let egui::Shape::Rect(r) = s {
                        if r.stroke.width > 0.0 && (22.0..360.0).contains(&r.rect.width()) {
                            assert!(
                                r.stroke.width >= 1.0 && r.stroke.color.a() == 255,
                                "rect_stroke invariant violated: {r:?}"
                            );
                        }
                    }
                }

                // 2. 250 mL state (water_cups = 1): shows 12.5% and `撤销本次`.
                let mut daily_one = DailyState {
                    water_cups: 1,
                    ..DailyState::default()
                };
                let (out_one, used_h_one, _) =
                    run_water_frame(&ctx, &env, &mut panel, &settings, &mut daily_one, width, Vec::new());
                assert!(
                    used_h_one <= 113.0,
                    "width={width} skin={preset:?} 250mL height {used_h_one} exceeds 113pt budget"
                );
                let labels_one = extract_labels(&out_one);
                let rect_one = |name: &str| {
                    labels_one
                        .iter()
                        .find(|(t, _)| t == name)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("250mL missing {name:?} in {labels_one:?}"))
                };
                for expected in [
                    "今日饮水",
                    "250 mL",
                    "目标 2,000 mL · 12.5%",
                    "记一杯 +250 mL",
                    "撤销本次",
                    "定时提醒",
                    "每 60 分钟",
                ] {
                    let r = rect_one(expected);
                    assert!(
                        bounds.expand(2.0).contains_rect(r),
                        "250mL {expected:?} clipped at width={width} skin={preset:?}: {r:?}"
                    );
                }
                assert!(
                    rect_one("目标 2,000 mL · 12.5%").right() < rect_one("撤销本次").left(),
                    "width={width} goal text collides with 撤销本次"
                );
            }
        }

        // 3. Interactive click verification: DrinkWater, UndoDrinkWater, OpenSettingsSection, SetWaterEnabled.
        let settings = Settings {
            desktop_skin: DesktopSkinPreset::ClassicBlack,
            paw_reduce_motion: true,
            water_enabled: true,
            water_goal_cups: 8,
            water_cup_ml: 250,
            water_interval_mins: 60,
            ..Settings::default()
        };
        let mut daily = DailyState {
            water_cups: 1,
            ..DailyState::default()
        };
        let mut panel = PawPanelState::default();
        let width = 348.0;
        let (frame, _, _) =
            run_water_frame(&ctx, &env, &mut panel, &settings, &mut daily, width, Vec::new());
        let labels = extract_labels(&frame);
        let center_of = |name: &str| {
            labels
                .iter()
                .find(|(t, _)| t == name)
                .unwrap_or_else(|| panic!("missing {name:?}"))
                .1
                .center()
        };

        let drink_cmds = click_point(&ctx, &env, &mut panel, &settings, &mut daily, width, center_of("记一杯 +250 mL"));
        assert!(
            drink_cmds.iter().any(|c| matches!(c, StageCommand::DrinkWater)),
            "clicking CTA should emit DrinkWater, got {drink_cmds:?}"
        );

        let undo_cmds = click_point(&ctx, &env, &mut panel, &settings, &mut daily, width, center_of("撤销本次"));
        assert!(
            undo_cmds.iter().any(|c| matches!(c, StageCommand::UndoDrinkWater)),
            "clicking 撤销本次 should emit UndoDrinkWater, got {undo_cmds:?}"
        );

        let today_cmds = click_point(&ctx, &env, &mut panel, &settings, &mut daily, width, center_of("今日饮水"));
        assert!(
            today_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::OpenSettingsSection(SettingsSection::Hydration))),
            "clicking 今日饮水 should open Hydration settings, got {today_cmds:?}"
        );

        let interval_cmds = click_point(&ctx, &env, &mut panel, &settings, &mut daily, width, center_of("每 60 分钟"));
        assert!(
            interval_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::OpenSettingsSection(SettingsSection::Hydration))),
            "clicking 每 60 分钟 should open Hydration settings, got {interval_cmds:?}"
        );

        let mut flat = Vec::new();
        for cs in &frame.shapes {
            collect_shapes(&cs.shape, &mut flat);
        }
        let switch_center = flat
            .iter()
            .find_map(|s| match s {
                egui::Shape::Rect(r)
                    if r.fill.a() == 255
                        && (r.rect.width() - 36.0).abs() < 1.5
                        && (r.rect.height() - 20.0).abs() < 1.5 =>
                {
                    Some(r.rect.center())
                }
                _ => None,
            })
            .expect("footer toggle switch track rect should be rendered");
        let switch_cmds = click_point(&ctx, &env, &mut panel, &settings, &mut daily, width, switch_center);
        assert!(
            switch_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::SetWaterEnabled(false))),
            "clicking toggle switch should emit SetWaterEnabled(false), got {switch_cmds:?}"
        );
    }
}
