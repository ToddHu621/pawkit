//! Shared settings controls migrated from legacy `settings_studio`:
//! collapsible drawer header, custom `.pawtheme` pack chips, and preview notch shell.

use crate::config::Settings;
use crate::ui::i18n::{active_locale, AppLocale};
use crate::ui::settings_view::SettingsSyncFlags;
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    paint_crisp_galley, paint_selection_check_badge, sfont, sfont_w, DesktopSkinPalette,
    SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use pawkit_core::{parse_hex_rgba, PawThemePack};

pub(crate) fn collapsible_drawer_header(
    ui: &mut egui::Ui,
    title: &str,
    summary: &str,
    open: &mut bool,
    pal: &SettingsPalette,
) {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    let bg = if resp.hovered() {
        pal.control_hover
    } else {
        pal.subtle_bg
    };
    ui.painter().rect_filled(rect, 9.5, bg);
    ui.painter().rect_stroke(
        rect,
        9.5,
        Stroke::new(
            0.85_f32,
            if *open { pal.input_border } else { pal.divider },
        ),
        StrokeKind::Inside,
    );

    let cx = rect.left() + 14.5;
    let cy = rect.center().y;
    let chev_col = if *open || resp.hovered() {
        pal.caramel
    } else {
        pal.muted
    };
    let st = Stroke::new(1.55_f32, chev_col);
    if *open {
        ui.painter()
            .line_segment([Pos2::new(cx - 3.6, cy - 1.6), Pos2::new(cx, cy + 2.0)], st);
        ui.painter()
            .line_segment([Pos2::new(cx, cy + 2.0), Pos2::new(cx + 3.6, cy - 1.6)], st);
    } else {
        ui.painter()
            .line_segment([Pos2::new(cx - 1.6, cy - 3.6), Pos2::new(cx + 2.0, cy)], st);
        ui.painter()
            .line_segment([Pos2::new(cx + 2.0, cy), Pos2::new(cx - 1.6, cy + 3.6)], st);
    }

    let tg = ui.painter().layout_no_wrap(
        title.to_string(),
        sfont_w(TypeRole::Callout, Weight::Medium),
        pal.text,
    );
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rect.left() + 27.0, rect.center().y - tg.size().y * 0.5),
        tg,
        pal.text,
    );

    if !summary.is_empty() {
        let sg = ui
            .painter()
            .layout_no_wrap(summary.to_string(), sfont(TypeRole::Footnote), pal.muted);
        let sx = (rect.right() - 12.0 - sg.size().x).max(rect.left() + 170.0);
        if sx + sg.size().x <= rect.right() - 6.0 {
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(sx, rect.center().y - sg.size().y * 0.5),
                sg,
                pal.muted,
            );
        }
    }

    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        *open = !*open;
    }
}

/// Compact inline selector for installed `.pawtheme` packs (rendered only when packs exist).
pub(crate) fn render_installed_theme_pack_chips(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    theme_packs: &[PawThemePack],
    flags: &mut SettingsSyncFlags,
) {
    if theme_packs.is_empty() {
        return;
    }
    let heading = match active_locale(ui.ctx()) {
        AppLocale::ZhCn => "自定义主题包",
        AppLocale::EnUs => "Custom Theme Packs",
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(7.0, 6.0);
        ui.label(
            egui::RichText::new(heading)
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
        );
        for pack in theme_packs {
            let selected = settings.custom_theme_pack_id.as_deref() == Some(pack.id.as_str());
            if render_theme_pack_chip(ui, pack, selected, pal).clicked() && !selected {
                settings.custom_theme_pack_id = Some(pack.id.clone());
                flags
                    .extra_commands
                    .push(StageCommand::SelectThemePack(Some(pack.id.clone())));
                flags.theme_pack_changed = true;
                flags.settings_changed = true;
            }
        }
    });
}

fn render_theme_pack_chip(
    ui: &mut egui::Ui,
    pack: &PawThemePack,
    selected: bool,
    pal: &SettingsPalette,
) -> egui::Response {
    let max_chip_w = ui.available_width().clamp(92.0, 210.0);
    let left_pad = 25.0_f32;
    let right_pad = if selected { 27.0 } else { 11.0 };
    let max_text_w = (max_chip_w - left_pad - right_pad).max(32.0);
    let fg = if selected { pal.caramel } else { pal.text };
    let font = sfont_w(
        TypeRole::Callout,
        if selected {
            Weight::Medium
        } else {
            Weight::Regular
        },
    );
    let raw = ui
        .painter()
        .layout_no_wrap(pack.name.clone(), font.clone(), fg);
    let galley = if raw.size().x <= max_text_w {
        raw
    } else {
        let mut job = egui::text::LayoutJob::single_section(
            pack.name.clone(),
            egui::text::TextFormat::simple(font, fg),
        );
        job.wrap.max_width = max_text_w;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        ui.painter().layout_job(job)
    };
    let desired = Vec2::new(
        (left_pad + galley.size().x + right_pad).min(max_chip_w),
        28.0,
    );
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &pack.name)
    });
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            pal.caramel_soft
        } else if resp.hovered() {
            pal.control_hover
        } else {
            pal.subtle_bg
        };
        ui.painter().rect_filled(rect, 8.5, fill);
        let stroke = if selected || resp.has_focus() {
            Stroke::new(1.25_f32, pal.caramel)
        } else if resp.hovered() {
            Stroke::new(1.0_f32, pal.input_border)
        } else {
            Stroke::new(1.0_f32, pal.divider)
        };
        ui.painter()
            .rect_stroke(rect, 8.5, stroke, StrokeKind::Inside);

        let accent = parse_hex_rgba(&pack.accent)
            .map(|[r, g, b, _]| Color32::from_rgb(r, g, b))
            .unwrap_or(pal.caramel);
        let dot_pos = Pos2::new(rect.left() + 13.0, rect.center().y);
        ui.painter().circle_filled(dot_pos, 4.4, accent);
        ui.painter()
            .circle_stroke(dot_pos, 4.4, Stroke::new(0.75_f32, pal.divider));

        paint_crisp_galley(
            ui.painter(),
            Pos2::new(rect.left() + left_pad, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );

        if selected {
            paint_selection_check_badge(
                ui.painter(),
                Pos2::new(rect.right() - 13.0, rect.center().y),
                6.0,
                pal.caramel,
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 绘制贴顶凹肩「刘海态」百宝袋预览壳体（顶部齐平 `rect.top()`，左右向外平滑过渡凹耳带 AA 羽化，底角圆润）。
pub(crate) fn paint_preview_notch_shell(
    painter: &egui::Painter,
    rect: Rect,
    ear_r: f32,
    bottom_r: f32,
    skin: &DesktopSkinPalette,
    ppp: f32,
) {
    let ear = ear_r.clamp(3.0, (rect.height() * 0.45).max(3.0));
    let br = bottom_r
        .clamp(4.0, (rect.width() * 0.4).min(rect.height() * 0.65).max(4.0));
    let br_u8 = br.round().clamp(1.0, 255.0) as u8;
    let aa = (0.95 / ppp.max(0.5)).min(ear * 0.35);

    let fill = if skin.custom_opacity || skin.surface_glass.a() < 255 {
        skin.surface_glass
    } else if skin.is_borderless_black {
        Color32::BLACK
    } else if skin.is_fluid_cloud {
        Color32::from_rgb(30, 34, 46)
    } else {
        skin.surface
    };

    if !skin.is_borderless_black && skin.shadow_rgba.a() > 0 {
        let shadow_rect = Rect::from_min_max(
            Pos2::new(rect.left() + 1.0, rect.top() + 2.0),
            Pos2::new(rect.right() - 1.0, rect.bottom() + 2.2),
        );
        painter.rect_filled(
            shadow_rect,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: br_u8,
                se: br_u8,
            },
            crate::ui::theme::linear_scale_alpha(
                skin.shadow_rgba,
                (f32::from((skin.shadow_rgba.a() / 2).max(16)) / f32::from(skin.shadow_rgba.a()))
                    .min(1.0),
            ),
        );
    }

    painter.rect_filled(
        rect,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: br_u8,
            se: br_u8,
        },
        fill,
    );

    const EAR_SEGS: usize = 12;
    let mut ear_mesh = egui::Mesh::default();
    let add_ear_fan = |mesh: &mut egui::Mesh,
                       corner: Pos2,
                       arc_center: Pos2,
                       a0: f32,
                       a1: f32,
                       col: Color32| {
        let base = mesh.vertices.len() as u32;
        let r_inner = (ear - aa).max(0.5);
        mesh.colored_vertex(corner, col);
        for i in 0..=EAR_SEGS {
            let a = a0 + (a1 - a0) * (i as f32 / EAR_SEGS as f32);
            let dir = Vec2::new(a.cos(), a.sin());
            mesh.colored_vertex(arc_center + dir * ear, col);
            mesh.colored_vertex(arc_center + dir * r_inner, Color32::TRANSPARENT);
        }
        for i in 0..EAR_SEGS as u32 {
            let o0 = base + 1 + i * 2;
            let f0 = o0 + 1;
            let o1 = o0 + 2;
            let f1 = o0 + 3;
            mesh.add_triangle(base, o0, o1);
            mesh.add_triangle(o0, f0, f1);
            mesh.add_triangle(o0, f1, o1);
        }
    };
    add_ear_fan(
        &mut ear_mesh,
        Pos2::new(rect.left() + 0.4, rect.top()),
        Pos2::new(rect.left() - ear, rect.top() + ear),
        -std::f32::consts::FRAC_PI_2,
        0.0,
        fill,
    );
    add_ear_fan(
        &mut ear_mesh,
        Pos2::new(rect.right() - 0.4, rect.top()),
        Pos2::new(rect.right() + ear, rect.top() + ear),
        std::f32::consts::PI,
        std::f32::consts::PI + std::f32::consts::FRAC_PI_2,
        fill,
    );
    painter.add(egui::Shape::mesh(ear_mesh));

    if skin.is_fluid_cloud {
        let clip_p = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        clip_p.circle_filled(
            Pos2::new(rect.left() + rect.width() * 0.28, rect.center().y),
            rect.height() * 0.72,
            Color32::from_rgba_unmultiplied(84, 152, 244, 62),
        );
        clip_p.circle_filled(
            Pos2::new(rect.left() + rect.width() * 0.72, rect.center().y + 1.0),
            rect.height() * 0.68,
            Color32::from_rgba_unmultiplied(156, 98, 224, 58),
        );
    } else if skin.is_liquid_glass {
        let clip_p = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        clip_p.rect_filled(
            Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.center().y)),
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(255, 255, 255, 68),
        );
    }

    let border_col = if skin.is_liquid_glass {
        Color32::from_rgba_unmultiplied(255, 255, 255, 195)
    } else if skin.is_borderless_black || skin.is_fluid_cloud {
        Color32::TRANSPARENT
    } else {
        skin.outer_border
    };
    if border_col.a() > 0 {
        let mut pts = Vec::with_capacity(EAR_SEGS * 2 + 24);
        let lc = Pos2::new(rect.left() - ear, rect.top() + ear);
        for i in 0..=EAR_SEGS {
            let a = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::FRAC_PI_2 * (i as f32 / EAR_SEGS as f32);
            pts.push(lc + Vec2::new(a.cos(), a.sin()) * ear);
        }
        let blc = Pos2::new(rect.left() + br, rect.bottom() - br);
        for i in 0..=8 {
            let a = std::f32::consts::PI - std::f32::consts::FRAC_PI_2 * (i as f32 / 8.0);
            pts.push(blc + Vec2::new(a.cos(), a.sin()) * br);
        }
        let brc = Pos2::new(rect.right() - br, rect.bottom() - br);
        for i in 0..=8 {
            let a = std::f32::consts::FRAC_PI_2 - std::f32::consts::FRAC_PI_2 * (i as f32 / 8.0);
            pts.push(brc + Vec2::new(a.cos(), a.sin()) * br);
        }
        let rc = Pos2::new(rect.right() + ear, rect.top() + ear);
        for i in 0..=EAR_SEGS {
            let a = std::f32::consts::PI
                + std::f32::consts::FRAC_PI_2 * (i as f32 / EAR_SEGS as f32);
            pts.push(rc + Vec2::new(a.cos(), a.sin()) * ear);
        }
        painter.add(egui::Shape::line(pts, Stroke::new(0.95_f32, border_col)));
    }
}
