//! 百宝袋小工具矢量图标库（柔彩 App 圆角方砖底座、耳机/喇叭/系统声音/铅笔线框图元）。

use super::super::assistant_tabs::{mix_tint, paint_sparkle_4pt};
use super::super::*;
use super::ios_ui::{ios_group_fill, ios_well_fill};
use crate::assist::toolbox_data::ToolboxTool;
use std::f32::consts::{PI, TAU};

/// 绘制清透柔彩 Soft-iOS 圆角矩形图标底座（自适应浅/深皮肤与置灰态）。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_pastel_icon_tile(
    painter: &egui::Painter,
    rect: Rect,
    light_bg: Color32,
    light_rim: Color32,
    dark_tint: Color32,
    hovered: bool,
    dimmed: bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> f32 {
    let r = (rect.width() * 0.268).clamp(5.0 * s, 9.5 * s);
    let (bg, rim) = if dimmed {
        let m = mix_tint(
            ios_well_fill(skin),
            dark_tint,
            if skin.is_dark { 0.14 } else { 0.08 },
        );
        (m, skin.hairline)
    } else if skin.is_dark {
        let base = mix_tint(
            ios_group_fill(skin),
            dark_tint,
            if hovered { 0.34 } else { 0.24 },
        );
        let stroke = Color32::from_rgba_unmultiplied(
            dark_tint.r(),
            dark_tint.g(),
            dark_tint.b(),
            if hovered { 105 } else { 66 },
        );
        (base, stroke)
    } else {
        let base = if hovered {
            mix_tint(light_bg, dark_tint, 0.08)
        } else {
            light_bg
        };
        let stroke = if hovered {
            mix_tint(light_rim, dark_tint, 0.22)
        } else {
            light_rim
        };
        (base, stroke)
    };

    if hovered && !dimmed {
        painter.rect_filled(
            rect.translate(Vec2::new(0.0, 1.2 * s)),
            r,
            Color32::from_rgba_unmultiplied(
                dark_tint.r(),
                dark_tint.g(),
                dark_tint.b(),
                if skin.is_dark { 36 } else { 24 },
            ),
        );
    }
    painter.rect_filled(rect, r, bg);
    painter.rect_stroke(rect, r, Stroke::new(0.85_f32, rim), StrokeKind::Inside);
    r
}

/// 通过工具注册表分派绘制柔彩 Soft-iOS 小工具圆角方砖图标。
pub(super) fn paint_toolbox_app_icon(
    painter: &egui::Painter,
    rect: Rect,
    tool: ToolboxTool,
    skin: &DesktopSkinPalette,
    hovered: bool,
    dimmed: bool,
    s: f32,
) {
    super::registry::handler(tool).paint_app_icon(painter, rect, skin, hovered, dimmed, s);
}

/// 音量混音图标：淡晴空蓝底 + 三轨竖向蓝色推子与交错白芯蓝环滑钮。
pub(super) fn paint_volume_app_icon(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    hovered: bool,
    dimmed: bool,
    s: f32,
) {
    let c = rect.center();
    let u = rect.width() / 28.0;
    let _ = paint_pastel_icon_tile(
        painter,
        rect,
        Color32::from_rgb(0xE7, 0xF3, 0xFF),
        Color32::from_rgb(0xCB, 0xE3, 0xFF),
        Color32::from_rgb(0x16, 0x77, 0xFF),
        hovered,
        dimmed,
        skin,
        s,
    );
    let fg = if dimmed {
        skin.text_muted
    } else if skin.is_dark {
        Color32::from_rgb(0x60, 0xA8, 0xFF)
    } else {
        Color32::from_rgb(0x16, 0x77, 0xFF)
    };
    let knob_bg = if dimmed {
        ios_well_fill(skin)
    } else if skin.is_dark {
        Color32::from_rgb(0x1E, 0x26, 0x36)
    } else {
        Color32::WHITE
    };
    let line_st = Stroke::new((1.55 * u).max(1.05), fg);
    let knob_st = Stroke::new((1.4 * u).max(1.0), fg);
    let knob_r = (2.35 * u).max(1.65);
    let specs = [(-5.6_f32, 1.8_f32), (0.0_f32, -2.6_f32), (5.6_f32, 2.8_f32)];
    for (dx, ky) in specs {
        let x = c.x + dx * u;
        painter.line_segment(
            [Pos2::new(x, c.y - 6.8 * u), Pos2::new(x, c.y + 6.8 * u)],
            line_st,
        );
        let kc = Pos2::new(x, c.y + ky * u);
        painter.circle_filled(kc, knob_r, knob_bg);
        painter.circle_stroke(kc, knob_r, knob_st);
    }
}

/// 精准秒表图标：淡长春花蓝底 + 清晰深岩灰秒表轮廓与亮蓝指针。
pub(super) fn paint_stopwatch_app_icon(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    hovered: bool,
    dimmed: bool,
    s: f32,
) {
    let c = rect.center();
    let u = rect.width() / 28.0;
    let _ = paint_pastel_icon_tile(
        painter,
        rect,
        Color32::from_rgb(0xEA, 0xEE, 0xFC),
        Color32::from_rgb(0xD0, 0xD9, 0xF7),
        Color32::from_rgb(0x4F, 0x73, 0xF8),
        hovered,
        dimmed,
        skin,
        s,
    );
    let body_col = if dimmed {
        skin.text_muted
    } else if skin.is_dark {
        Color32::from_rgb(0xC8, 0xD4, 0xEC)
    } else {
        Color32::from_rgb(0x3B, 0x4A, 0x6B)
    };
    let hand_col = if dimmed {
        skin.text_muted
    } else if skin.is_dark {
        Color32::from_rgb(0x60, 0xA5, 0xFA)
    } else {
        Color32::from_rgb(0x25, 0x63, 0xEB)
    };
    let dial_fill = if dimmed {
        Color32::TRANSPARENT
    } else if skin.is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 16)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 210)
    };
    let sw = (1.55 * u).max(1.05);
    let st = Stroke::new(sw, body_col);
    let dc = Pos2::new(c.x, c.y + 1.3 * u);
    let dr = 7.1 * u;

    painter.line_segment(
        [
            Pos2::new(c.x - 2.3 * u, c.y - 8.1 * u),
            Pos2::new(c.x + 2.3 * u, c.y - 8.1 * u),
        ],
        Stroke::new((1.7 * u).max(1.1), body_col),
    );
    painter.line_segment(
        [Pos2::new(c.x, c.y - 8.1 * u), Pos2::new(c.x, dc.y - dr)],
        st,
    );
    painter.line_segment(
        [
            Pos2::new(dc.x + 4.9 * u, dc.y - 4.9 * u),
            Pos2::new(dc.x + 6.4 * u, dc.y - 6.4 * u),
        ],
        Stroke::new((1.5 * u).max(1.0), body_col),
    );

    if dial_fill != Color32::TRANSPARENT {
        painter.circle_filled(dc, dr, dial_fill);
    }
    painter.circle_stroke(dc, dr, st);
    painter.line_segment(
        [dc, Pos2::new(dc.x + 3.4 * u, dc.y - 3.4 * u)],
        Stroke::new((1.75 * u).max(1.15), hand_col),
    );
    painter.circle_filled(dc, (1.4 * u).max(1.0), hand_col);
}

/// 随手记便签图标：淡奶油黄底 + 暖白折角便签纸与两条金黄横线。
pub(super) fn paint_notes_app_icon(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    hovered: bool,
    dimmed: bool,
    s: f32,
) {
    let c = rect.center();
    let u = rect.width() / 28.0;
    let _ = paint_pastel_icon_tile(
        painter,
        rect,
        Color32::from_rgb(0xFF, 0xF4, 0xD4),
        Color32::from_rgb(0xF5, 0xDF, 0x9E),
        Color32::from_rgb(0xF5, 0x9E, 0x0B),
        hovered,
        dimmed,
        skin,
        s,
    );
    let paper_bg = if dimmed {
        ios_well_fill(skin)
    } else if skin.is_dark {
        Color32::from_rgb(0x36, 0x2F, 0x20)
    } else {
        Color32::from_rgb(0xFF, 0xFD, 0xF5)
    };
    let gold = if dimmed {
        skin.text_muted
    } else if skin.is_dark {
        Color32::from_rgb(0xFB, 0xBF, 0x24)
    } else {
        Color32::from_rgb(0xD9, 0x93, 0x12)
    };
    let fold_col = if dimmed {
        skin.hairline
    } else if skin.is_dark {
        Color32::from_rgb(0xB4, 0x7A, 0x16)
    } else {
        Color32::from_rgb(0xF5, 0xC6, 0x52)
    };

    let note_r = Rect::from_center_size(c, Vec2::splat(14.6 * u));
    let nr = 2.6 * u;
    painter.rect_filled(note_r, nr, paper_bg);
    painter.rect_stroke(
        note_r,
        nr,
        Stroke::new((1.35 * u).max(1.0), gold),
        StrokeKind::Inside,
    );

    let fold = 4.6 * u;
    let corner_pts = vec![
        Pos2::new(note_r.right() - fold, note_r.bottom()),
        Pos2::new(note_r.right() - fold, note_r.bottom() - fold),
        Pos2::new(note_r.right(), note_r.bottom() - fold),
    ];
    painter.add(egui::Shape::convex_polygon(
        corner_pts,
        fold_col,
        Stroke::NONE,
    ));

    let line_st = Stroke::new((1.35 * u).max(0.95), gold);
    painter.line_segment(
        [
            Pos2::new(note_r.left() + 3.0 * u, c.y - 2.6 * u),
            Pos2::new(note_r.right() - 3.0 * u, c.y - 2.6 * u),
        ],
        line_st,
    );
    painter.line_segment(
        [
            Pos2::new(note_r.left() + 3.0 * u, c.y + 0.9 * u),
            Pos2::new(note_r.right() - 5.0 * u, c.y + 0.9 * u),
        ],
        line_st,
    );
}

/// 纪念日图标：淡樱花粉底 + 白色日历卡、珊瑚红页眉、双挂环与居中珊瑚爱心。
pub(super) fn paint_anniversary_app_icon(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    hovered: bool,
    dimmed: bool,
    s: f32,
) {
    let c = rect.center();
    let u = rect.width() / 28.0;
    let _ = paint_pastel_icon_tile(
        painter,
        rect,
        Color32::from_rgb(0xFD, 0xEB, 0xED),
        Color32::from_rgb(0xF8, 0xCD, 0xD4),
        Color32::from_rgb(0xF4, 0x3F, 0x5E),
        hovered,
        dimmed,
        skin,
        s,
    );
    let coral = if dimmed {
        skin.text_muted
    } else if skin.is_dark {
        Color32::from_rgb(0xFB, 0x71, 0x85)
    } else {
        Color32::from_rgb(0xF4, 0x3F, 0x5E)
    };
    let sheet_bg = if dimmed {
        ios_well_fill(skin)
    } else if skin.is_dark {
        Color32::from_rgb(0x32, 0x26, 0x2B)
    } else {
        Color32::WHITE
    };
    let sheet = Rect::from_center_size(
        Pos2::new(c.x, c.y + 1.0 * u),
        Vec2::new(15.2 * u, 14.4 * u),
    );
    let sr = 2.6 * u;
    painter.rect_filled(sheet, sr, sheet_bg);

    let band_h = 4.3 * u;
    let band_r = Rect::from_min_size(sheet.min, Vec2::new(sheet.width(), band_h));
    let clip_p = painter.with_clip_rect(painter.clip_rect().intersect(band_r));
    clip_p.rect_filled(sheet, sr, coral);
    painter.rect_stroke(
        sheet,
        sr,
        Stroke::new(
            (1.05 * u).max(0.8),
            Color32::from_rgba_unmultiplied(coral.r(), coral.g(), coral.b(), 140),
        ),
        StrokeKind::Inside,
    );

    let ring_st = Stroke::new((1.5 * u).max(1.0), coral);
    for dx in [-3.8_f32, 3.8_f32] {
        let rx = c.x + dx * u;
        painter.line_segment(
            [
                Pos2::new(rx, sheet.top() - 2.0 * u),
                Pos2::new(rx, sheet.top() + 1.3 * u),
            ],
            ring_st,
        );
    }

    let hc = Pos2::new(
        c.x,
        band_r.bottom() + (sheet.bottom() - band_r.bottom()) * 0.50,
    );
    painter.circle_filled(Pos2::new(hc.x - 1.9 * u, hc.y - 0.9 * u), 2.1 * u, coral);
    painter.circle_filled(Pos2::new(hc.x + 1.9 * u, hc.y - 0.9 * u), 2.1 * u, coral);
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(hc.x - 3.8 * u, hc.y - 0.1 * u),
            Pos2::new(hc.x + 3.8 * u, hc.y - 0.1 * u),
            Pos2::new(hc.x, hc.y + 3.9 * u),
        ],
        coral,
        Stroke::NONE,
    ));
}

/// 每秒收入图标：淡薄荷绿底 + 翠绿圆环与居中加粗 `¥` 符号。
pub(super) fn paint_salary_app_icon(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    hovered: bool,
    dimmed: bool,
    s: f32,
) {
    let c = rect.center();
    let u = rect.width() / 28.0;
    let _ = paint_pastel_icon_tile(
        painter,
        rect,
        Color32::from_rgb(0xE5, 0xF6, 0xE9),
        Color32::from_rgb(0xC2, 0xEA, 0xCA),
        Color32::from_rgb(0x10, 0xB9, 0x81),
        hovered,
        dimmed,
        skin,
        s,
    );
    let emerald = if dimmed {
        skin.text_muted
    } else if skin.is_dark {
        Color32::from_rgb(0x34, 0xD3, 0x99)
    } else {
        Color32::from_rgb(0x10, 0x9E, 0x59)
    };
    painter.circle_stroke(c, 8.2 * u, Stroke::new((1.95 * u).max(1.3), emerald));

    let main_st = Stroke::new((1.75 * u).max(1.2), emerald);
    let bar_st = Stroke::new((1.4 * u).max(1.0), emerald);
    let j = Pos2::new(c.x, c.y - 0.3 * u);
    painter.line_segment([Pos2::new(c.x - 3.5 * u, c.y - 4.4 * u), j], main_st);
    painter.line_segment([Pos2::new(c.x + 3.5 * u, c.y - 4.4 * u), j], main_st);
    painter.line_segment(
        [Pos2::new(c.x, c.y - 0.5 * u), Pos2::new(c.x, c.y + 4.9 * u)],
        main_st,
    );
    painter.line_segment(
        [
            Pos2::new(c.x - 3.3 * u, c.y + 0.6 * u),
            Pos2::new(c.x + 3.3 * u, c.y + 0.6 * u),
        ],
        bar_st,
    );
    painter.line_segment(
        [
            Pos2::new(c.x - 3.3 * u, c.y + 2.9 * u),
            Pos2::new(c.x + 3.3 * u, c.y + 2.9 * u),
        ],
        bar_st,
    );
}

/// 敲木鱼图标：淡暖琥珀底 + 迷你立体暖檀木鱼、斜倚木鱼槌与金色星芒。
pub(super) fn paint_muyu_app_icon(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    hovered: bool,
    dimmed: bool,
    s: f32,
) {
    let c = rect.center();
    let u = rect.width() / 28.0;
    let _ = paint_pastel_icon_tile(
        painter,
        rect,
        Color32::from_rgb(0xFD, 0xF3, 0xE1),
        Color32::from_rgb(0xF2, 0xDC, 0xBA),
        Color32::from_rgb(0xD9, 0x77, 0x06),
        hovered,
        dimmed,
        skin,
        s,
    );
    let fc = Pos2::new(c.x - 1.2 * u, c.y + 2.1 * u);
    let rx = 7.9 * u;
    let ry = 5.9 * u;
    let mut body_pts = Vec::with_capacity(20);
    for i in 0..20 {
        let a = (i as f32 / 20.0) * TAU;
        let ca = a.cos();
        let sa = a.sin();
        let top_taper = 1.0 - 0.06 * (-sa).max(0.0);
        let bot_flat = if sa > 0.0 { 0.90_f32 } else { 1.0_f32 };
        body_pts.push(Pos2::new(
            fc.x + ca * rx * top_taper,
            fc.y + sa * ry * bot_flat,
        ));
    }
    let wood_fill = if dimmed {
        mix_tint(
            ios_well_fill(skin),
            Color32::from_rgb(0xC9, 0x82, 0x3E),
            0.30,
        )
    } else if skin.is_dark {
        Color32::from_rgb(0xD9, 0x94, 0x52)
    } else {
        Color32::from_rgb(0xC9, 0x82, 0x3E)
    };
    let wood_rim = if dimmed {
        skin.hairline
    } else {
        Color32::from_rgb(0x7C, 0x45, 0x18)
    };
    painter.add(egui::Shape::convex_polygon(
        body_pts,
        wood_fill,
        Stroke::new((1.0 * u).max(0.8), wood_rim),
    ));

    let cavity = if dimmed {
        skin.text_muted
    } else {
        Color32::from_rgb(0x4E, 0x2A, 0x10)
    };
    painter.line_segment(
        [
            Pos2::new(fc.x + 7.2 * u, fc.y + 0.5 * u),
            Pos2::new(fc.x + 1.2 * u, fc.y + 0.9 * u),
        ],
        Stroke::new((1.55 * u).max(1.0), cavity),
    );
    painter.circle_filled(
        Pos2::new(fc.x + 1.0 * u, fc.y + 0.9 * u),
        (1.75 * u).max(1.1),
        cavity,
    );

    let handle_col = if dimmed {
        skin.text_muted
    } else {
        Color32::from_rgb(0xA6, 0x62, 0x26)
    };
    let head_col = if dimmed {
        wood_fill
    } else {
        Color32::from_rgb(0xF6, 0xD1, 0x9B)
    };
    let tip = Pos2::new(fc.x + 2.4 * u, fc.y - 5.9 * u);
    let end = Pos2::new(c.x + 8.6 * u, c.y - 7.8 * u);
    painter.line_segment([end, tip], Stroke::new((1.45 * u).max(1.0), handle_col));
    painter.circle_filled(tip, (2.15 * u).max(1.4), head_col);
    painter.circle_stroke(
        tip,
        (2.15 * u).max(1.4),
        Stroke::new((0.75 * u).max(0.6), wood_rim),
    );

    if !dimmed {
        let spark = Color32::from_rgb(0xF5, 0x9E, 0x0B);
        paint_sparkle_4pt(
            painter,
            Pos2::new(c.x - 6.8 * u, c.y - 6.0 * u),
            (2.2 * u).max(1.5),
            spark,
        );
        painter.circle_filled(
            Pos2::new(c.x - 3.3 * u, c.y - 8.2 * u),
            (0.9 * u).max(0.7),
            spark,
        );
    }
}

/// 矢量喇叭/静音图标（线框锐利，供音量混音与敲木鱼音效开关共用）。
pub(super) fn paint_speaker_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    volume: f32,
    muted: bool,
    color: Color32,
) {
    let u = size / 14.0;
    let sw = (1.3 * u).max(1.0);
    let st = Stroke::new(sw, color);

    let body = vec![
        Pos2::new(center.x - 5.2 * u, center.y - 2.0 * u),
        Pos2::new(center.x - 2.4 * u, center.y - 2.0 * u),
        Pos2::new(center.x + 0.6 * u, center.y - 4.5 * u),
        Pos2::new(center.x + 0.6 * u, center.y + 4.5 * u),
        Pos2::new(center.x - 2.4 * u, center.y + 2.0 * u),
        Pos2::new(center.x - 5.2 * u, center.y + 2.0 * u),
    ];
    painter.add(egui::Shape::closed_line(body, st));

    if muted || volume <= 0.004 {
        painter.line_segment(
            [
                Pos2::new(center.x + 2.4 * u, center.y - 2.2 * u),
                Pos2::new(center.x + 5.6 * u, center.y + 2.2 * u),
            ],
            st,
        );
        painter.line_segment(
            [
                Pos2::new(center.x + 5.6 * u, center.y - 2.2 * u),
                Pos2::new(center.x + 2.4 * u, center.y + 2.2 * u),
            ],
            st,
        );
    } else {
        let paint_arc = |r: f32| {
            let mut pts = Vec::with_capacity(7);
            for i in 0..=6 {
                let a = -0.78 + 1.56 * (i as f32 / 6.0);
                pts.push(Pos2::new(
                    center.x + 1.2 * u + r * a.cos(),
                    center.y + r * a.sin(),
                ));
            }
            painter.add(egui::Shape::line(pts, st));
        };
        paint_arc(2.5 * u);
        if volume > 0.45 {
            paint_arc(4.8 * u);
        }
    }
}

/// 绘制清爽线框耳机图标（用于主音频设备检测到耳机/蓝牙耳机时）。
pub(super) fn paint_headphone_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let u = size / 14.0;
    let sw = (1.35 * u).max(1.05);
    let st = Stroke::new(sw, color);

    let r = 5.2 * u;
    let mut arc = Vec::with_capacity(13);
    for i in 0..=12 {
        let a = PI + PI * (i as f32 / 12.0);
        arc.push(Pos2::new(
            center.x + r * a.cos(),
            center.y + 0.6 * u + r * a.sin(),
        ));
    }
    painter.add(egui::Shape::line(arc, st));

    let cup_w = 2.6 * u;
    let cup_h = 5.2 * u;
    let cup_r = 1.15 * u;
    let left_cup = Rect::from_center_size(
        Pos2::new(center.x - 4.7 * u, center.y + 2.4 * u),
        Vec2::new(cup_w, cup_h),
    );
    let right_cup = Rect::from_center_size(
        Pos2::new(center.x + 4.7 * u, center.y + 2.4 * u),
        Vec2::new(cup_w, cup_h),
    );
    painter.rect_stroke(left_cup, cup_r, st, StrokeKind::Inside);
    painter.rect_stroke(right_cup, cup_r, st, StrokeKind::Inside);
}

/// 矢量系统声音音符图标（用于「系统声音」行）。
pub(super) fn paint_system_sound_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let u = size / 16.0;
    let sw = (1.35 * u).max(1.05);
    let st = Stroke::new(sw, color);
    painter.line_segment(
        [
            Pos2::new(center.x - 2.6 * u, center.y + 3.2 * u),
            Pos2::new(center.x - 2.6 * u, center.y - 4.0 * u),
        ],
        st,
    );
    painter.line_segment(
        [
            Pos2::new(center.x + 3.6 * u, center.y + 2.0 * u),
            Pos2::new(center.x + 3.6 * u, center.y - 5.0 * u),
        ],
        st,
    );
    painter.line_segment(
        [
            Pos2::new(center.x - 2.6 * u, center.y - 4.0 * u),
            Pos2::new(center.x + 3.6 * u, center.y - 5.0 * u),
        ],
        Stroke::new(sw * 1.4, color),
    );
    painter.circle_filled(
        Pos2::new(center.x - 4.2 * u, center.y + 3.6 * u),
        2.0 * u,
        color,
    );
    painter.circle_filled(
        Pos2::new(center.x + 2.0 * u, center.y + 2.4 * u),
        2.0 * u,
        color,
    );
}

/// 绘制锐利矢量编辑铅笔图标（用于每秒收入顶栏「改薪」胶囊）。
pub(super) fn paint_pencil_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let u = size / 10.0;
    let sw = (1.15 * u).max(0.95);
    let st = Stroke::new(sw, color);
    let tip = Pos2::new(center.x - 3.6 * u, center.y + 3.6 * u);
    let p_a = Pos2::new(center.x - 2.4 * u, center.y + 0.8 * u);
    let p_b = Pos2::new(center.x + 1.8 * u, center.y - 3.4 * u);
    let p_c = Pos2::new(center.x + 3.4 * u, center.y - 1.8 * u);
    let p_d = Pos2::new(center.x - 0.8 * u, center.y + 2.4 * u);
    painter.add(egui::Shape::closed_line(vec![tip, p_a, p_b, p_c, p_d], st));
    painter.line_segment(
        [
            Pos2::new(center.x + 0.7 * u, center.y - 2.3 * u),
            Pos2::new(center.x + 2.3 * u, center.y - 0.7 * u),
        ],
        st,
    );
}

/// 区域截图与贴图图标：淡薄荷翠绿底 + 四角取景框 + 中心清透选区与星芒角标。
pub(super) fn paint_screenshot_app_icon(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    hovered: bool,
    dimmed: bool,
    s: f32,
) {
    let c = rect.center();
    let u = rect.width() / 28.0;
    let _ = paint_pastel_icon_tile(
        painter,
        rect,
        Color32::from_rgb(0xE4, 0xF8, 0xEE),
        Color32::from_rgb(0xBE, 0xEC, 0xD4),
        Color32::from_rgb(0x16, 0xA3, 0x4A),
        hovered,
        dimmed,
        skin,
        s,
    );
    let emerald = if dimmed {
        skin.text_muted
    } else if skin.is_dark {
        Color32::from_rgb(0x4A, 0xDE, 0x80)
    } else {
        Color32::from_rgb(0x16, 0xA3, 0x4A)
    };
    let inner_fill = if dimmed {
        Color32::TRANSPARENT
    } else if skin.is_dark {
        Color32::from_rgba_unmultiplied(74, 222, 128, 34)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 215)
    };

    let box_r = Rect::from_center_size(c, Vec2::new(11.6 * u, 9.6 * u));
    if inner_fill != Color32::TRANSPARENT {
        painter.rect_filled(box_r, 2.2 * u, inner_fill);
    }
    painter.rect_stroke(
        box_r,
        2.2 * u,
        Stroke::new((1.35 * u).max(0.95), emerald),
        StrokeKind::Inside,
    );

    // 四个翠绿取景角与控制圆点
    let st_corner = Stroke::new((1.65 * u).max(1.1), emerald);
    let ext = 7.4 * u;
    let arm = 3.1 * u;
    for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let corner = Pos2::new(c.x + sx * ext, c.y + sy * (ext * 0.88));
        painter.line_segment([corner, Pos2::new(corner.x - sx * arm, corner.y)], st_corner);
        painter.line_segment([corner, Pos2::new(corner.x, corner.y - sy * arm)], st_corner);
    }

    if !dimmed {
        let spark_col = if skin.is_dark {
            Color32::from_rgb(0x86, 0xEF, 0xAC)
        } else {
            Color32::from_rgb(0x22, 0xC5, 0x5E)
        };
        paint_sparkle_4pt(
            painter,
            Pos2::new(c.x + 2.1 * u, c.y - 0.8 * u),
            2.3 * u,
            spark_col,
        );
    }
}

/// 窗口图钉图标：淡薰衣草紫底 + 叠层半透明双窗口 + 右上角 45° 倾斜精雕图钉。
pub(super) fn paint_window_pin_app_icon(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    hovered: bool,
    dimmed: bool,
    s: f32,
) {
    let c = rect.center();
    let u = rect.width() / 28.0;
    let _ = paint_pastel_icon_tile(
        painter,
        rect,
        Color32::from_rgb(0xF2, 0xEC, 0xFF),
        Color32::from_rgb(0xDC, 0xCD, 0xFF),
        Color32::from_rgb(0x7C, 0x3A, 0xED),
        hovered,
        dimmed,
        skin,
        s,
    );

    let violet = if dimmed {
        skin.text_muted
    } else if skin.is_dark {
        Color32::from_rgb(0xA7, 0x8B, 0xFA)
    } else {
        Color32::from_rgb(0x7C, 0x3A, 0xED)
    };
    let pin_col = if dimmed {
        skin.text_muted
    } else if skin.is_dark {
        Color32::from_rgb(0xC4, 0xB5, 0xFD)
    } else {
        Color32::from_rgb(0x6D, 0x28, 0xD9)
    };
    let back_fill = if dimmed {
        Color32::TRANSPARENT
    } else if skin.is_dark {
        Color32::from_rgba_unmultiplied(167, 139, 250, 30)
    } else {
        Color32::from_rgba_unmultiplied(124, 58, 237, 26)
    };
    let back_rim = Color32::from_rgba_unmultiplied(
        violet.r(),
        violet.g(),
        violet.b(),
        if dimmed {
            95
        } else if skin.is_dark {
            120
        } else {
            108
        },
    );
    let front_fill = if dimmed {
        ios_well_fill(skin)
    } else if skin.is_dark {
        Color32::from_rgb(0x2A, 0x22, 0x3C)
    } else {
        Color32::WHITE
    };

    // 底层半透明副窗口（向左下偏移，表达叠层与透明度调节语义）
    let back_r = Rect::from_center_size(
        Pos2::new(c.x - 3.0 * u, c.y + 3.0 * u),
        Vec2::new(11.0 * u, 8.6 * u),
    );
    let back_rad = 2.1 * u;
    if back_fill != Color32::TRANSPARENT {
        painter.rect_filled(back_r, back_rad, back_fill);
    }
    painter.rect_stroke(
        back_r,
        back_rad,
        Stroke::new((1.05 * u).max(0.8), back_rim),
        StrokeKind::Inside,
    );

    // 前景置顶主窗口（带顶栏分隔线与迷你窗控圆点）
    let front_r = Rect::from_center_size(
        Pos2::new(c.x - 1.0 * u, c.y + 1.0 * u),
        Vec2::new(11.6 * u, 9.0 * u),
    );
    let front_rad = 2.2 * u;
    painter.rect_filled(front_r, front_rad, front_fill);
    let titlebar_sep = Color32::from_rgba_unmultiplied(
        violet.r(),
        violet.g(),
        violet.b(),
        if dimmed { 68 } else { 82 },
    );
    painter.line_segment(
        [
            Pos2::new(front_r.left() + 1.0 * u, front_r.top() + 2.8 * u),
            Pos2::new(front_r.right() - 1.0 * u, front_r.top() + 2.8 * u),
        ],
        Stroke::new((0.85 * u).max(0.7), titlebar_sep),
    );
    let dot_y = front_r.top() + 1.5 * u;
    let dot_r = (0.62 * u).max(0.55);
    painter.circle_filled(Pos2::new(front_r.left() + 2.1 * u, dot_y), dot_r, violet);
    painter.circle_filled(
        Pos2::new(front_r.left() + 3.9 * u, dot_y),
        dot_r,
        Color32::from_rgba_unmultiplied(violet.r(), violet.g(), violet.b(), 155),
    );
    painter.rect_stroke(
        front_r,
        front_rad,
        Stroke::new((1.3 * u).max(0.95), violet),
        StrokeKind::Inside,
    );

    // 45° 倾斜精雕图钉（针尖钉入前景窗口右上区域，柄帽舒展于右上留白）
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let ax = Vec2::new(k, -k);
    let pr = Vec2::new(-k, -k);
    let anchor = Pos2::new(c.x + 1.5 * u, c.y - 0.7 * u);
    let pt = |along: f32, perp: f32| anchor + ax * (along * u) + pr * (perp * u);

    // 针尖落点微影
    if !dimmed {
        painter.circle_filled(
            anchor,
            (0.9 * u).max(0.65),
            Color32::from_rgba_unmultiplied(pin_col.r(), pin_col.g(), pin_col.b(), 64),
        );
    }

    // 尖锐斜针
    painter.line_segment(
        [pt(0.0, 0.0), pt(3.9, 0.0)],
        Stroke::new((1.45 * u).max(1.0), pin_col),
    );

    // 宽帽檐 / 压环（圆角胶囊横条）
    let flange_r = (0.65 * u).max(0.55);
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(3.4, -3.1),
            pt(3.4, 3.1),
            pt(4.7, 3.1),
            pt(4.7, -3.1),
        ],
        pin_col,
        Stroke::NONE,
    ));
    painter.circle_filled(pt(4.05, -3.1), flange_r, pin_col);
    painter.circle_filled(pt(4.05, 3.1), flange_r, pin_col);

    // 收腰柱颈
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(4.5, -2.0),
            pt(4.5, 2.0),
            pt(7.5, 1.45),
            pt(7.5, -1.45),
        ],
        pin_col,
        Stroke::NONE,
    ));

    // 圆润顶帽
    let cap_r = (0.75 * u).max(0.6);
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(7.3, -2.6),
            pt(7.3, 2.6),
            pt(8.8, 2.6),
            pt(8.8, -2.6),
        ],
        pin_col,
        Stroke::NONE,
    ));
    painter.circle_filled(pt(8.05, -2.6), cap_r, pin_col);
    painter.circle_filled(pt(8.05, 2.6), cap_r, pin_col);

    if !dimmed {
        painter.circle_filled(
            pt(8.05, 1.05),
            (0.55 * u).max(0.45),
            Color32::from_rgba_unmultiplied(255, 255, 255, 180),
        );
    }
}

/// 顶部灵动岛药丸与行内按钮共用的迷你 45° 倾斜图钉矢量字形。
pub(super) fn paint_window_pin_capsule_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    _s: f32,
) {
    let u = size / 12.0;
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let ax = Vec2::new(k, -k);
    let pr = Vec2::new(-k, -k);
    let pt = |along: f32, perp: f32| center + ax * (along * u) + pr * (perp * u);

    // 针尖（左下）到压环
    painter.line_segment(
        [pt(-5.2, 0.0), pt(-0.8, 0.0)],
        Stroke::new((1.35 * u).max(1.05), color),
    );

    // 宽帽檐
    let flange_r = (0.7 * u).max(0.55);
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(-1.2, -3.1),
            pt(-1.2, 3.1),
            pt(0.2, 3.1),
            pt(0.2, -3.1),
        ],
        color,
        Stroke::NONE,
    ));
    painter.circle_filled(pt(-0.5, -3.1), flange_r, color);
    painter.circle_filled(pt(-0.5, 3.1), flange_r, color);

    // 柱颈
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(0.0, -2.0),
            pt(0.0, 2.0),
            pt(3.2, 1.45),
            pt(3.2, -1.45),
        ],
        color,
        Stroke::NONE,
    ));

    // 圆润顶帽
    let cap_r = (0.75 * u).max(0.6);
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(3.0, -2.55),
            pt(3.0, 2.55),
            pt(4.5, 2.55),
            pt(4.5, -2.55),
        ],
        color,
        Stroke::NONE,
    ));
    painter.circle_filled(pt(3.75, -2.55), cap_r, color);
    painter.circle_filled(pt(3.75, 2.55), cap_r, color);
}
