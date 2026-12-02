//! 助手分页与通知列表共用的轻量化绘制原语（空状态插画、实心胶囊按钮、虚线框与抗锯齿裁切排版）。

use super::*;
use crate::ui::island_paint;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};
use std::f32::consts::{FRAC_PI_2, PI};

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(super) enum EmptyIllustration {
    ShelfTray { bob: f32 },
    TodoChecklistSparkle,
    ClipboardShield,
    LayeredCards,
    CalendarBell,
    SunlitCalendarCheck,
    MailLockShield,
    MailRadarCheck,
    WeatherSunCloud,
    CarePawHeart,
}

#[inline]
pub(super) fn mix_tint(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        ch(a.r(), b.r()),
        ch(a.g(), b.g()),
        ch(a.b(), b.b()),
        ch(a.a(), b.a()),
    )
}

/// 抗锯齿圆角虚线框（支持静态呼吸态与拖入流动相位）。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_dashed_rounded_rect(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    stroke_w: f32,
    color: Color32,
    dash: f32,
    gap: f32,
    phase: f32,
) {
    if !rect.is_positive() {
        return;
    }
    let r = radius
        .min(rect.width() * 0.46)
        .min(rect.height() * 0.46)
        .max(0.0);
    let mut pts = Vec::with_capacity(44);
    let push_corner = |cx: f32, cy: f32, a0: f32, out: &mut Vec<Pos2>| {
        for i in 0..=9 {
            let a = a0 + FRAC_PI_2 * (i as f32 / 9.0);
            out.push(Pos2::new(cx + r * a.cos(), cy + r * a.sin()));
        }
    };
    push_corner(rect.right() - r, rect.top() + r, -FRAC_PI_2, &mut pts);
    push_corner(rect.right() - r, rect.bottom() - r, 0.0, &mut pts);
    push_corner(rect.left() + r, rect.bottom() - r, FRAC_PI_2, &mut pts);
    push_corner(rect.left() + r, rect.top() + r, PI, &mut pts);
    if let Some(&first) = pts.first() {
        pts.push(first);
    }
    let period = (dash + gap).max(1.0);
    let offset = phase.rem_euclid(period);
    let shapes = egui::Shape::dashed_line_with_offset(
        &pts,
        Stroke::new(stroke_w, color),
        &[dash],
        &[gap],
        offset,
    );
    painter.extend(shapes);
}

/// 纯凸多边形拼合的锐利四角星芒（避免凹多边形三角剖分伪影）。
pub(super) fn paint_sparkle_4pt(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let w = r * 0.30;
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - r, center.y),
            Pos2::new(center.x, center.y - w),
            Pos2::new(center.x + r, center.y),
            Pos2::new(center.x, center.y + w),
        ],
        color,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x, center.y - r),
            Pos2::new(center.x + w, center.y),
            Pos2::new(center.x, center.y + r),
            Pos2::new(center.x - w, center.y),
        ],
        color,
        Stroke::NONE,
    ));
}

pub(super) fn fit_single_line_galley(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap.max_width = max_width.max(24.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    painter.layout_job(job)
}

/// 提取 `Galley` 首行基线 Y 偏移，用于分字号数值（如 `00:00` 与 `.00`）与顶栏日期/时间严格基线对齐。
pub(super) fn galley_baseline_y(galley: &egui::Galley) -> f32 {
    galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first())
        .map_or(galley.size().y * 0.8, |glyph| glyph.pos.y)
}

/// 判断 `WS_EX_NOACTIVATE` 非激活窗口下 `TextEdit` 是否正请求或持有键盘焦点：
/// egui 的 `resp.has_focus()` 在 `i.focused == false` 时恒为 `false`，会导致无法触发窗口激活的死锁；
/// 因此必须联合检查 `memory.has_focus(id)` 与本帧点击/获焦状态。
pub(super) fn text_edit_wants_focus(resp: &egui::Response) -> bool {
    resp.has_focus()
        || resp.ctx.memory(|m| m.has_focus(resp.id))
        || ((resp.clicked() || resp.gained_focus()) && resp.enabled())
}

/// 绘制全系列同源纸墨双阶矢量空状态插画（遵循 `Paper → Ink` 单轴美学）。
pub(super) fn paint_empty_illustration(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    art: EmptyIllustration,
    skin: &DesktopSkinPalette,
    active_t: f32,
) {
    let u = size / 32.0;
    let tone_soft = skin.neutral_chip;
    let tone_mid = mix_tint(skin.text_muted, skin.text_secondary, 0.45);
    let tone_ink = mix_tint(
        skin.text_secondary,
        skin.text_primary,
        (0.45 + active_t * 0.45).clamp(0.0, 1.0),
    );
    let plate_fill = skin.selected_pill;
    let opaque_border = Color32::from_rgb(
        skin.selected_pill_border.r(),
        skin.selected_pill_border.g(),
        skin.selected_pill_border.b(),
    );
    let plate_stroke = Stroke::new((1.05 * u).max(1.0), opaque_border);

    match art {
        EmptyIllustration::ShelfTray { bob } => {
            let shade = mix_tint(tone_soft, skin.text_muted, 0.34);
            let lip = mix_tint(
                skin.text_secondary,
                skin.text_primary,
                0.52 + active_t * 0.35,
            );
            island_paint::paint_tray_icon(painter, center, size, bob, lip, shade);
        }
        EmptyIllustration::TodoChecklistSparkle => {
            let back = Rect::from_center_size(
                center + Vec2::new(-2.4 * u, 1.2 * u),
                Vec2::new(17.5 * u, 20.5 * u),
            );
            painter.rect_filled(back, 4.2 * u, tone_soft);
            let card = Rect::from_center_size(
                center + Vec2::new(1.0 * u, 0.2 * u),
                Vec2::new(18.5 * u, 21.5 * u),
            );
            painter.rect_filled(card, 4.5 * u, plate_fill);
            painter.rect_stroke(card, 4.5 * u, plate_stroke, StrokeKind::Inside);

            for (idx, dy) in [-4.2f32, 2.8f32].into_iter().enumerate() {
                let cy = card.center().y + dy * u;
                let cx = card.left() + 5.2 * u;
                let col = if idx == 0 { tone_ink } else { tone_mid };
                painter.circle_filled(Pos2::new(cx, cy), 2.4 * u, tone_soft);
                paint_check_glyph(painter, Pos2::new(cx, cy), 2.1 * u, col);
                let line_w = if idx == 0 { 6.8 * u } else { 5.0 * u };
                painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(cx + 3.8 * u, cy - 0.85 * u),
                        Vec2::new(line_w, 1.7 * u),
                    ),
                    0.85 * u,
                    skin.text_muted.gamma_multiply(0.55),
                );
            }
            paint_sparkle_4pt(
                painter,
                center + Vec2::new(10.2 * u, -8.8 * u),
                3.4 * u,
                tone_mid,
            );
        }
        EmptyIllustration::ClipboardShield => {
            island_paint::paint_clipboard_icon(painter, center, size * 0.75, tone_ink, tone_soft);
        }
        EmptyIllustration::LayeredCards => {
            let back = Rect::from_center_size(
                center + Vec2::new(-3.8 * u, -2.8 * u),
                Vec2::new(18.5 * u, 13.0 * u),
            );
            painter.rect_filled(back, 3.6 * u, tone_soft);
            let mid = Rect::from_center_size(
                center + Vec2::new(0.0, 0.2 * u),
                Vec2::new(19.5 * u, 13.5 * u),
            );
            painter.rect_filled(mid, 3.8 * u, skin.neutral_chip_hover);
            let front = Rect::from_center_size(
                center + Vec2::new(3.2 * u, 3.2 * u),
                Vec2::new(20.5 * u, 14.0 * u),
            );
            painter.rect_filled(front, 4.0 * u, plate_fill);
            painter.circle_filled(
                Pos2::new(front.left() + 4.5 * u, front.center().y - 1.8 * u),
                2.0 * u,
                tone_ink,
            );
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(front.left() + 8.0 * u, front.center().y - 2.6 * u),
                    Vec2::new(9.0 * u, 1.7 * u),
                ),
                0.85 * u,
                skin.text_secondary.gamma_multiply(0.75),
            );
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(front.left() + 4.0 * u, front.center().y + 2.0 * u),
                    Vec2::new(11.5 * u, 1.5 * u),
                ),
                0.75 * u,
                skin.text_muted.gamma_multiply(0.45),
            );
        }
        EmptyIllustration::CalendarBell => {
            let cal = Rect::from_center_size(
                center + Vec2::new(-1.6 * u, 0.8 * u),
                Vec2::new(19.5 * u, 19.0 * u),
            );
            painter.rect_filled(cal, 4.2 * u, plate_fill);
            let hdr = Rect::from_min_size(cal.min, Vec2::new(cal.width(), 5.4 * u));
            painter.rect_filled(hdr, 4.2 * u, tone_soft);
            for dx in [-4.6f32, 4.6] {
                painter.line_segment(
                    [
                        Pos2::new(cal.center().x + dx * u, cal.top() - 1.8 * u),
                        Pos2::new(cal.center().x + dx * u, cal.top() + 1.8 * u),
                    ],
                    Stroke::new(1.5 * u, tone_ink),
                );
            }
            for (gx, gy) in [(-4.8f32, -0.2f32), (0.0, -0.2), (-4.8, 4.0)] {
                painter.rect_filled(
                    Rect::from_center_size(
                        cal.center() + Vec2::new(gx * u, (gy + 1.8) * u),
                        Vec2::splat(2.6 * u),
                    ),
                    0.8 * u,
                    skin.text_muted.gamma_multiply(0.45),
                );
            }
            let bc = center + Vec2::new(7.4 * u, 6.0 * u);
            painter.circle_filled(bc, 6.0 * u, tone_ink);
            paint_swinging_bell(painter, bc, 8.0 * u, skin.surface, 0.0, false);
        }
        EmptyIllustration::SunlitCalendarCheck => {
            let cal = Rect::from_center_size(
                center + Vec2::new(0.0, 0.8 * u),
                Vec2::new(19.5 * u, 18.5 * u),
            );
            painter.rect_filled(cal, 4.4 * u, plate_fill);
            painter.line_segment(
                [
                    Pos2::new(cal.left() + 2.5 * u, cal.top() + 5.0 * u),
                    Pos2::new(cal.right() - 2.5 * u, cal.top() + 5.0 * u),
                ],
                Stroke::new((1.0 * u).max(1.0), skin.stage_border),
            );
            let chk_c = cal.center() + Vec2::new(0.0, 2.0 * u);
            painter.circle_filled(chk_c, 4.6 * u, tone_soft);
            paint_check_glyph(painter, chk_c, 3.0 * u, tone_ink);
        }
        EmptyIllustration::MailLockShield => {
            let env = Rect::from_center_size(
                center + Vec2::new(-1.6 * u, 0.6 * u),
                Vec2::new(21.0 * u, 15.5 * u),
            );
            painter.rect_filled(env, 3.8 * u, plate_fill);
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(env.left() + 1.8 * u, env.top() + 2.0 * u),
                    env.center() + Vec2::new(0.0, 1.8 * u),
                    Pos2::new(env.right() - 1.8 * u, env.top() + 2.0 * u),
                ],
                Stroke::new(1.25 * u, tone_mid),
            ));
            let lc = center + Vec2::new(7.6 * u, 5.8 * u);
            painter.circle_filled(lc, 5.8 * u, tone_ink);
            let shackle_c = lc + Vec2::new(0.0, -1.4 * u);
            let shackle_pts: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let a = PI + PI * (i as f32 / 10.0);
                    Pos2::new(
                        shackle_c.x + 2.0 * u * a.cos(),
                        shackle_c.y + 2.0 * u * a.sin(),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(
                shackle_pts,
                Stroke::new(1.2 * u, skin.surface),
            ));
            let lock_body =
                Rect::from_center_size(lc + Vec2::new(0.0, 1.2 * u), Vec2::new(5.8 * u, 4.4 * u));
            painter.rect_filled(lock_body, 1.2 * u, skin.surface);
            painter.circle_filled(lock_body.center(), 0.75 * u, tone_ink);
        }
        EmptyIllustration::MailRadarCheck => {
            let env = Rect::from_center_size(
                center + Vec2::new(-1.8 * u, 1.8 * u),
                Vec2::new(20.5 * u, 15.0 * u),
            );
            painter.rect_filled(env, 3.8 * u, plate_fill);
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(env.left() + 1.8 * u, env.top() + 2.0 * u),
                    env.center() + Vec2::new(0.0, 1.6 * u),
                    Pos2::new(env.right() - 1.8 * u, env.top() + 2.0 * u),
                ],
                Stroke::new(1.25 * u, tone_mid),
            ));
            let rc = center + Vec2::new(6.4 * u, -4.6 * u);
            painter.circle_filled(rc, 2.0 * u, skin.sage);
            for (rad, alpha) in [(5.0 * u, 0.72f32), (8.2 * u, 0.38)] {
                let pts: Vec<Pos2> = (0..=10)
                    .map(|i| {
                        let a = -FRAC_PI_2 * 1.15 + FRAC_PI_2 * 1.3 * (i as f32 / 10.0);
                        Pos2::new(rc.x + rad * a.cos(), rc.y + rad * a.sin())
                    })
                    .collect();
                painter.add(egui::Shape::line(
                    pts,
                    Stroke::new(1.15 * u, tone_mid.gamma_multiply(alpha)),
                ));
            }
        }
        EmptyIllustration::WeatherSunCloud => {
            island_paint::paint_weather_illustration(
                painter,
                center,
                27.0 * u,
                1,
                true,
                !skin.is_dark,
            );
        }
        EmptyIllustration::CarePawHeart => {
            paint_paw_icon(
                painter,
                center + Vec2::new(-0.6 * u, 0.8 * u),
                size / 15.5,
                tone_ink,
            );
            paint_sparkle_4pt(
                painter,
                center + Vec2::new(8.8 * u, -6.8 * u),
                3.1 * u,
                tone_mid,
            );
        }
    }
}

/// 画布优先极简空状态/未开启引导区（100% 透明底、零描边实心胶囊按钮、支持多行折行副文案防撑宽）。
#[allow(dead_code, clippy::too_many_arguments)]
pub(super) fn render_showcase_empty_card(
    ui: &mut egui::Ui,
    id_salt: &str,
    art: EmptyIllustration,
    headline: &str,
    subtitle: &str,
    cta_label: Option<&str>,
    _cta_is_primary: bool,
    dashed_frame: bool,
    s: f32,
) -> bool {
    let skin = active_desktop_skin(ui.ctx());
    let avail_w = ui.available_width().max(120.0);
    let has_cta = cta_label.is_some();
    let card_h = if has_cta {
        (106.0 * s).max(84.0)
    } else {
        (86.0 * s).max(64.0)
    };
    let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
    ui.add_space((3.0 * s).max(3.0));
    let card_r = 12.0 * s;

    if dashed_frame {
        let dash_col = mix_tint(skin.stage_border, skin.text_muted, 0.36);
        paint_dashed_rounded_rect(
            ui.painter(),
            card_rect.shrink(1.0 * s),
            (card_r - 1.0 * s).max(4.0),
            1.05 * s,
            dash_col,
            4.5 * s,
            3.5 * s,
            0.0,
        );
    }

    let inner_w = (card_rect.width() - 22.0 * s).max(60.0);
    let icon_y = if has_cta {
        card_rect.top() + 21.0 * s
    } else {
        card_rect.top() + 24.0 * s
    };
    paint_empty_illustration(
        ui.painter(),
        Pos2::new(card_rect.center().x, icon_y),
        28.0 * s,
        art,
        &skin,
        0.0,
    );

    let head_g = fit_single_line_galley(
        ui.painter(),
        headline,
        tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
        skin.text_primary,
        inner_w,
    );
    let head_y = if has_cta {
        card_rect.top() + 40.5 * s
    } else {
        card_rect.top() + 45.5 * s
    };
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(card_rect.center().x - head_g.size().x * 0.5, head_y),
        head_g,
        skin.text_primary,
    );

    let mut sub_job = LayoutJob::single_section(
        subtitle.to_owned(),
        TextFormat::simple(tfont(Surface::Panel, TypeRole::Footnote, s), skin.text_muted),
    );
    sub_job.wrap.max_width = inner_w;
    sub_job.wrap.max_rows = 2;
    sub_job.wrap.break_anywhere = true;
    let sub_g = ui.painter().layout_job(sub_job);
    let sub_y = if has_cta {
        card_rect.top() + 57.0 * s
    } else {
        card_rect.top() + 63.5 * s
    };
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(card_rect.center().x - sub_g.size().x * 0.5, sub_y),
        sub_g,
        skin.text_muted,
    );

    if let Some(cta) = cta_label {
        let btn_g = fit_single_line_galley(
            ui.painter(),
            cta,
            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
            skin.text_primary,
            (inner_w - 20.0 * s).max(40.0),
        );
        let btn_h = (24.0 * s).clamp(22.5, 28.5);
        let btn_w = (btn_g.size().x + 22.0 * s).clamp(64.0 * s, inner_w);
        let btn_rect = Rect::from_center_size(
            Pos2::new(
                card_rect.center().x,
                card_rect.bottom() - btn_h * 0.5 - (5.0 * s).max(4.0),
            ),
            Vec2::new(btn_w, btn_h),
        );
        let resp = ui
            .interact(
                btn_rect,
                ui.id().with(("peeko_empty_cta", id_salt)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), cta)
        });
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed {
            btn_rect.shrink(0.55 * s)
        } else {
            btn_rect
        };
        let bg = if pressed {
            mix_tint(skin.neutral_chip_hover, skin.text_primary, 0.08)
        } else if resp.hovered() {
            skin.neutral_chip_hover
        } else {
            skin.neutral_chip
        };
        ui.painter().rect_filled(draw_r, draw_r.height() * 0.5, bg);
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - btn_g.mesh_bounds.center().to_vec2(),
            btn_g,
            skin.text_primary,
        );
        return resp.clicked();
    }

    false
}

/// 零描边实心胶囊按钮（语义字阶版本，保证完全不透明底色，杜绝圆弧接缝白点）。
#[allow(clippy::too_many_arguments)]
pub(super) fn island_pill_btn_role(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    label: &str,
    role: TypeRole,
    weight: Weight,
    height: f32,
    pad_x: f32,
    bg: Color32,
    hover_bg: Color32,
    fg: Color32,
    s: f32,
) -> egui::Response {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, role, weight, s),
        fg,
    );
    let w = (g.size().x + pad_x * 2.0).max(height);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::click());
    let _ = id_salt;
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.5 * s) } else { rect };
        let fill = if pressed {
            mix_tint(hover_bg, fg, 0.08)
        } else if resp.hovered() {
            hover_bg
        } else {
            bg
        };
        let opaque_fill = Color32::from_rgb(fill.r(), fill.g(), fill.b());
        ui.painter()
            .rect_filled(draw, draw.height() * 0.5, opaque_fill);
        paint_crisp_galley(
            ui.painter(),
            draw.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 兼容旧签名的零描边实心胶囊按钮（按字号自动映射至 Type System v2 语义角色）。
#[allow(dead_code, clippy::too_many_arguments)]
pub(super) fn island_pill_btn(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    label: &str,
    font_pt: f32,
    weight: Weight,
    height: f32,
    pad_x: f32,
    bg: Color32,
    hover_bg: Color32,
    fg: Color32,
    s: f32,
) -> egui::Response {
    let role = if font_pt >= 12.5 {
        TypeRole::Headline
    } else if font_pt >= 11.2 {
        TypeRole::Callout
    } else if font_pt >= 10.6 {
        TypeRole::Footnote
    } else {
        TypeRole::Caption
    };
    island_pill_btn_role(
        ui, id_salt, label, role, weight, height, pad_x, bg, hover_bg, fg, s,
    )
}

#[inline]
fn opaque_stroke_over(base: Color32, stroke_col: Color32) -> Color32 {
    let solid_base = Color32::from_rgb(base.r(), base.g(), base.b());
    if stroke_col.a() == 255 {
        stroke_col
    } else if stroke_col.a() == 0 {
        solid_base
    } else {
        mix_rgb(
            solid_base,
            Color32::from_rgb(stroke_col.r(), stroke_col.g(), stroke_col.b()),
            f32::from(stroke_col.a()) / 255.0,
        )
    }
}

pub(super) fn paw_primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let skin = active_desktop_skin(ui.ctx());
    paw_semantic_button(ui, label, skin.caramel)
}

fn paw_semantic_button(ui: &mut egui::Ui, label: &str, _accent: Color32) -> egui::Response {
    let skin = active_desktop_skin(ui.ctx());
    let s = active_drawer_scale(ui.ctx());
    let ink = skin.text_primary;
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
        ink,
    );
    let h = 25.0 * s;
    let w = (g.size().x + 18.0 * s).max(46.0 * s);
    let (rect, button) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    button.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = button.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.55 * s) } else { rect };
        let r = draw.height() * 0.5;
        let raw_bg = if pressed {
            mix_rgb(skin.neutral_chip_hover, skin.text_primary, 0.08)
        } else if button.hovered() {
            skin.neutral_chip_hover
        } else {
            skin.neutral_chip
        };
        let bg = Color32::from_rgb(raw_bg.r(), raw_bg.g(), raw_bg.b());
        ui.painter().rect_filled(draw, r, bg);
        if button.has_focus() {
            let focus_col = if skin.selected_pill_border.a() > 0 {
                opaque_stroke_over(bg, skin.selected_pill_border)
            } else {
                mix_rgb(bg, skin.text_primary, 0.45)
            };
            ui.painter().rect_stroke(
                draw,
                r,
                Stroke::new((1.2 * s).max(1.0), focus_col),
                StrokeKind::Inside,
            );
        }
        paint_crisp_galley(
            ui.painter(),
            draw.center() - g.mesh_bounds.center().to_vec2(),
            g,
            ink,
        );
    }
    button.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn panel_borderless_chip(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    s: f32,
) -> egui::Response {
    let skin = active_desktop_skin(ui.ctx());
    let ink = if selected {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    let weight = if selected {
        Weight::Medium
    } else {
        Weight::Regular
    };
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, TypeRole::Callout, weight, s),
        ink,
    );
    let h = 22.0 * s;
    let (rect, button) =
        ui.allocate_exact_size(Vec2::new(g.size().x + 13.5 * s, h), Sense::click());
    button.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    if ui.is_rect_visible(rect) {
        let pressed = button.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.45 * s) } else { rect };
        let r = draw.height() * 0.5;
        let stroke_w = (1.0 * s).max(1.0);
        if selected {
            let pill_bg = Color32::from_rgb(
                skin.selected_pill.r(),
                skin.selected_pill.g(),
                skin.selected_pill.b(),
            );
            ui.painter().rect_filled(
                draw.translate(Vec2::new(0.0, 1.0 * s)),
                r,
                skin.selected_pill_shadow,
            );
            ui.painter().rect_filled(draw, r, pill_bg);
            if skin.selected_pill_border.a() > 0 {
                ui.painter().rect_stroke(
                    draw,
                    r,
                    Stroke::new(
                        stroke_w,
                        opaque_stroke_over(pill_bg, skin.selected_pill_border),
                    ),
                    StrokeKind::Inside,
                );
            }
        } else {
            let raw_bg = if pressed {
                mix_rgb(skin.neutral_chip_hover, skin.text_primary, 0.08)
            } else if button.hovered() {
                skin.neutral_chip_hover
            } else {
                skin.neutral_chip
            };
            let bg = Color32::from_rgb(raw_bg.r(), raw_bg.g(), raw_bg.b());
            ui.painter().rect_filled(draw, r, bg);
            if button.has_focus() {
                let focus_col = if skin.selected_pill_border.a() > 0 {
                    opaque_stroke_over(bg, skin.selected_pill_border)
                } else {
                    mix_rgb(bg, skin.text_primary, 0.45)
                };
                ui.painter().rect_stroke(
                    draw,
                    r,
                    Stroke::new(stroke_w, focus_col),
                    StrokeKind::Inside,
                );
            }
        }
        let text_col = if selected || button.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        paint_crisp_galley(
            ui.painter(),
            draw.center() - g.mesh_bounds.center().to_vec2(),
            g,
            text_col,
        );
    }
    button.on_hover_cursor(CursorIcon::PointingHand)
}
