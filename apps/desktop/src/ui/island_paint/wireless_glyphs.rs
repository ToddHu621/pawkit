use super::fade_alpha;
use super::primitives::stroke_arc;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// 24 类无线设备纯几何矢量图元（零 `Shape::Text`，同时适配顶栏小胶囊与展开页大圆环）。
pub fn paint_wireless_device_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    kind: crate::assist::bluetooth::BtDeviceKind,
    color: Color32,
) {
    use crate::assist::bluetooth::BtDeviceKind;
    let r = radius.max(3.0);
    let sw = (r * 0.16).clamp(1.05, 2.2);
    let thin_sw = (r * 0.12).clamp(0.95, 1.65);
    let st = Stroke::new(sw, color);
    let thin = Stroke::new(thin_sw, color);
    let soft = fade_alpha(color, 0.24);
    let at = |x: f32, y: f32| Pos2::new(center.x + x * r, center.y + y * r);

    match kind {
        BtDeviceKind::Headphones | BtDeviceKind::Bone => {
            // 经典头戴式耳机（Lucide / SF Symbols 比例）：圆润半圆头梁 + 柔和半透明胶囊耳罩 + 内侧柔垫装饰线
            let arch_c = at(0.0, 0.06);
            let arch_r = r * 0.72;
            let cup_top_y = center.y + 0.06 * r;
            let cup_h = r * 0.56;
            let cup_w = r * 0.36;
            let mut band_pts = Vec::with_capacity(36);
            band_pts.push(Pos2::new(center.x - arch_r, cup_top_y + sw * 0.4));
            for i in 0..=32 {
                let a = PI + PI * (i as f32 / 32.0);
                band_pts.push(Pos2::new(
                    arch_c.x + arch_r * a.cos(),
                    arch_c.y + arch_r * a.sin(),
                ));
            }
            band_pts.push(Pos2::new(center.x + arch_r, cup_top_y + sw * 0.4));
            painter.add(egui::Shape::line(band_pts, st));
            if r >= 11.0 {
                stroke_arc(
                    painter,
                    arch_c,
                    arch_r - sw * 0.95,
                    PI + 0.50,
                    TAU - 0.50,
                    (thin_sw * 0.75).max(0.95),
                    fade_alpha(color, 0.34),
                );
            }
            let big_r = (r * 0.15).round().clamp(1.0, 6.0) as u8;
            let cush_w = (r * 0.085).clamp(0.85, 1.45);
            for side in [-1.0_f32, 1.0] {
                // 头梁外缘与耳罩外侧描边零缝对齐，无缝衔接耳罩外脊
                let (min_x, max_x, cr) = if side < 0.0 {
                    let lx = center.x - arch_r - sw * 0.5;
                    (
                        lx,
                        lx + cup_w,
                        egui::CornerRadius {
                            nw: 0,
                            ne: big_r,
                            se: big_r,
                            sw: big_r,
                        },
                    )
                } else {
                    let rx = center.x + arch_r + sw * 0.5;
                    (
                        rx - cup_w,
                        rx,
                        egui::CornerRadius {
                            nw: big_r,
                            ne: 0,
                            se: big_r,
                            sw: big_r,
                        },
                    )
                };
                let cup = Rect::from_min_max(
                    Pos2::new(min_x, cup_top_y),
                    Pos2::new(max_x, cup_top_y + cup_h),
                );
                painter.rect_filled(cup.shrink(sw * 0.35), cr, soft);
                painter.rect_stroke(cup, cr, st, StrokeKind::Inside);

                // 耳罩内侧柔垫装饰条（清晰凸显耳罩层次，大小尺寸均利落）
                let inner_edge_x = if side < 0.0 { max_x } else { min_x };
                let cush_cx = inner_edge_x - side * (cush_w * 0.95);
                let cush = Rect::from_center_size(
                    Pos2::new(cush_cx, cup.center().y),
                    Vec2::new(cush_w, cup_h * 0.58),
                );
                painter.rect_filled(cush, cush_w * 0.5, fade_alpha(color, 0.52));
            }
        }
        BtDeviceKind::OpenEar => {
            // 开放式耳夹耳机（如 Bose Ultra Open / 华为 FreeClip）：流线 C 形声学耳桥 + 球形发声豆 + 胶囊电池仓体
            let cuff_c = at(-0.04, 0.02);
            let cuff_r = r * 0.56;
            stroke_arc(painter, cuff_c, cuff_r, -PI * 0.68, PI * 0.68, sw * 1.05, color);
            let bead_c = at(-0.34, -0.44);
            let bead_r = (r * 0.24).max(1.7);
            painter.circle_filled(bead_c, bead_r, soft);
            painter.circle_stroke(bead_c, bead_r, st);
            let barrel = Rect::from_center_size(at(-0.30, 0.44), Vec2::new(r * 0.44, r * 0.34));
            let barrel_rad = r * 0.16;
            painter.rect_filled(barrel.shrink(sw * 0.25), barrel_rad, soft);
            painter.rect_stroke(barrel, barrel_rad, st, StrokeKind::Inside);
            if r >= 10.5 {
                painter.circle_filled(bead_c, (r * 0.085).max(0.95), color);
            }
        }
        BtDeviceKind::EarbudsStem | BtDeviceKind::EarbudsStemTips => {
            // 单只柄式无线耳塞（AirPods / AirPods Pro）：统一描边 + 半透明柔填美学
            let has_tips = kind == BtDeviceKind::EarbudsStemTips;
            let shift_x = if has_tips { 0.12 } else { 0.0 };
            let hx0 = center.x + (-0.46 + shift_x) * r;
            let hx1 = center.x + (0.40 + shift_x) * r;
            let hy0 = center.y - 0.70 * r;
            let hy1 = center.y + 0.02 * r;
            let head_cy = (hy0 + hy1) * 0.5;
            let hr = (hy1 - hy0) * 0.5;
            let tr = r * 0.28;
            let sx0 = hx1 - r * 0.30;
            let sy1 = center.y + 0.72 * r;
            let sr = (hx1 - sx0) * 0.5;
            let neck_r = r * 0.08;

            // 半透明柔填（头部与耳柄严格以 y = hy1 分界，零叠色）
            let mut head_fill = Vec::with_capacity(20);
            for i in 0..=10 {
                let a = FRAC_PI_2 + PI * (i as f32 / 10.0);
                head_fill.push(Pos2::new(hx0 + hr + hr * a.cos(), head_cy + hr * a.sin()));
            }
            for i in 0..=6 {
                let a = 1.5 * PI + FRAC_PI_2 * (i as f32 / 6.0);
                head_fill.push(Pos2::new(hx1 - tr + tr * a.cos(), hy0 + tr + tr * a.sin()));
            }
            head_fill.push(Pos2::new(hx1, hy1));
            painter.add(egui::Shape::convex_polygon(head_fill, soft, Stroke::NONE));

            let mut stem_fill = Vec::with_capacity(14);
            stem_fill.push(Pos2::new(sx0, hy1));
            stem_fill.push(Pos2::new(hx1, hy1));
            for i in 0..=10 {
                let a = PI * (i as f32 / 10.0);
                stem_fill.push(Pos2::new(sx0 + sr + sr * a.cos(), sy1 - sr + sr * a.sin()));
            }
            painter.add(egui::Shape::convex_polygon(stem_fill, soft, Stroke::NONE));

            // 一体连续外轮廓描边（无颈部交叉线）
            let mut outline = Vec::with_capacity(38);
            for i in 0..=10 {
                let a = FRAC_PI_2 + PI * (i as f32 / 10.0);
                outline.push(Pos2::new(hx0 + hr + hr * a.cos(), head_cy + hr * a.sin()));
            }
            for i in 0..=6 {
                let a = 1.5 * PI + FRAC_PI_2 * (i as f32 / 6.0);
                outline.push(Pos2::new(hx1 - tr + tr * a.cos(), hy0 + tr + tr * a.sin()));
            }
            for i in 0..=10 {
                let a = PI * (i as f32 / 10.0);
                outline.push(Pos2::new(sx0 + sr + sr * a.cos(), sy1 - sr + sr * a.sin()));
            }
            for i in 0..=5 {
                let a = -FRAC_PI_2 * (i as f32 / 5.0);
                outline.push(Pos2::new(
                    sx0 - neck_r + neck_r * a.cos(),
                    hy1 + neck_r + neck_r * a.sin(),
                ));
            }
            painter.add(egui::Shape::closed_line(outline, st));

            // 声学网孔点缀与 Pro 硅胶耳套
            let vent = Rect::from_center_size(
                Pos2::new(hx0 + r * 0.28, head_cy),
                Vec2::new((r * 0.11).max(1.05), (r * 0.24).max(1.7)),
            );
            painter.rect_filled(vent, (r * 0.055).max(0.5), color);
            if r >= 11.0 {
                painter.line_segment(
                    [
                        Pos2::new(sx0 + sr, hy1 + r * 0.18),
                        Pos2::new(sx0 + sr, hy1 + r * 0.44),
                    ],
                    Stroke::new((thin_sw * 0.72).max(0.9), fade_alpha(color, 0.48)),
                );
            }
            if has_tips {
                let tip_w = (r * 0.25).max(1.5);
                let tip_h = r * 0.50;
                let tip = Rect::from_min_max(
                    Pos2::new(hx0 - sw * 0.45 - tip_w, head_cy - tip_h * 0.5),
                    Pos2::new(hx0 - sw * 0.45, head_cy + tip_h * 0.5),
                );
                let tip_rad = tip_w * 0.48;
                painter.rect_filled(tip.shrink(thin_sw * 0.3), tip_rad, soft);
                painter.rect_stroke(tip, tip_rad, thin, StrokeKind::Inside);
            }
        }
        BtDeviceKind::Earbuds => {
            // 豆式真无线耳塞（Galaxy Buds / Sony WF）：统一描边 + 半透明柔填流线豆体 + 左上声学圆帽 + 触控高光点
            let body_c = at(0.08, 0.04);
            let rx = r * 0.46;
            let ry = r * 0.62;
            let (sin_a, cos_a) = (-0.36_f32).sin_cos();
            let mut bean = Vec::with_capacity(28);
            for i in 0..28 {
                let a = (i as f32 / 28.0) * TAU;
                let lx = rx * (1.0 - 0.10 * a.sin()) * a.cos();
                let ly = ry * a.sin();
                bean.push(Pos2::new(
                    body_c.x + lx * cos_a - ly * sin_a,
                    body_c.y + lx * sin_a + ly * cos_a,
                ));
            }
            // 左上声学耳帽（精准锚定豆体轮廓两点，绝不穿透内部柔填）
            let p_lo = bean[16];
            let p_hi = bean[19];
            let tip_c = Pos2::new((p_lo.x + p_hi.x) * 0.5, (p_lo.y + p_hi.y) * 0.5);
            let chord = p_hi - p_lo;
            let tip_r = (chord.length() * 0.50).max(1.1);
            let v_lo = p_lo - tip_c;
            let v_hi = p_hi - tip_c;
            let a_start = v_lo.y.atan2(v_lo.x);
            let mut a_end = v_hi.y.atan2(v_hi.x);
            while a_end <= a_start {
                a_end += TAU;
            }
            let mid_a = (a_start + a_end) * 0.5;
            let mid_pt = tip_c + Vec2::new(tip_r * mid_a.cos(), tip_r * mid_a.sin());
            let (arc_a0, arc_a1) = if mid_pt.distance_sq(body_c) >= tip_c.distance_sq(body_c) {
                (a_start, a_end)
            } else {
                (a_end, a_start + TAU)
            };
            let tip_pts: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let a = arc_a0 + (arc_a1 - arc_a0) * (i as f32 / 10.0);
                    tip_c + Vec2::new(tip_r * a.cos(), tip_r * a.sin())
                })
                .collect();
            painter.add(egui::Shape::convex_polygon(tip_pts.clone(), soft, Stroke::NONE));
            painter.add(egui::Shape::line(tip_pts, thin));

            painter.add(egui::Shape::convex_polygon(bean.clone(), soft, Stroke::NONE));
            painter.add(egui::Shape::closed_line(bean, st));

            let touch_c = at(0.14, 0.04);
            painter.circle_filled(touch_c, (r * 0.125).clamp(1.05, 2.2), color);
            if r >= 10.5 {
                painter.circle_stroke(
                    touch_c,
                    r * 0.25,
                    Stroke::new((thin_sw * 0.78).max(0.9), fade_alpha(color, 0.45)),
                );
            }
        }
        BtDeviceKind::HearingAid => {
            // 助听器：单侧耳后弧 + 声学导管与耳塞 + 微声波弧
            stroke_arc(painter, at(-0.04, -0.02), r * 0.54, PI * 0.72, TAU - 0.18, sw, color);
            painter.circle_filled(at(-0.34, 0.38), (r * 0.22).max(1.5), color);
            stroke_arc(painter, at(0.18, -0.18), r * 0.42, -0.95, 0.45, thin_sw, fade_alpha(color, 0.78));
        }
        BtDeviceKind::Mouse => {
            // 无线鼠标：加宽流线机身 + 顶部左右分键缝 + 圆润实体滚轮胶囊
            let body = Rect::from_center_size(center, Vec2::new(r * 1.26, r * 1.72));
            let rad = r * 0.62;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.line_segment([at(0.0, -0.82), at(0.0, -0.10)], thin);
            if r >= 9.0 {
                painter.line_segment(
                    [at(-0.56, -0.10), at(0.56, -0.10)],
                    Stroke::new(thin_sw, fade_alpha(color, 0.48)),
                );
            }
            let wheel = Rect::from_center_size(
                at(0.0, -0.40),
                Vec2::new((r * 0.23).max(1.55), (r * 0.42).max(2.6)),
            );
            painter.rect_filled(wheel, (r * 0.115).max(0.75), color);
        }
        BtDeviceKind::Keyboard => {
            // 无线键盘：宽圆角底盘 + 两排实体圆角键帽（小尺寸自适应 3 列、大尺寸 4 列）+ 底部空格胶囊
            let body = Rect::from_center_size(center, Vec2::new(r * 1.70, r * 1.12));
            let rad = r * 0.22;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            let cols: &[f32] = if r < 8.5 {
                &[-0.44, 0.0, 0.44]
            } else {
                &[-0.51, -0.17, 0.17, 0.51]
            };
            let key_w = if r < 8.5 {
                (r * 0.26).max(1.55)
            } else {
                (r * 0.23).max(1.6)
            };
            let key_h = (r * 0.17).max(1.25);
            let key_rad = (r * 0.055).max(0.4);
            for row_y in [-0.23_f32, 0.02] {
                for &col_x in cols {
                    let key = Rect::from_center_size(at(col_x, row_y), Vec2::new(key_w, key_h));
                    painter.rect_filled(key, key_rad, color);
                }
            }
            let spacebar = Rect::from_center_size(
                at(0.0, 0.28),
                Vec2::new(r * 0.90, (r * 0.15).max(1.25)),
            );
            painter.rect_filled(spacebar, (r * 0.075).max(0.5), color);
        }
        BtDeviceKind::Trackpad => {
            // 无线触控板：圆角方板 + 底部按压区分割线
            let body = Rect::from_center_size(center, Vec2::new(r * 1.50, r * 1.16));
            let rad = r * 0.18;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.line_segment([at(-0.66, 0.22), at(0.66, 0.22)], thin);
            painter.line_segment([at(0.0, 0.22), at(0.0, 0.52)], thin);
        }
        BtDeviceKind::Pen | BtDeviceKind::Presenter => {
            // 手写笔 / 翻页笔：45° 斜向笔身 + 笔尖（翻页笔右上发射光点）
            let shaft = vec![
                at(0.38, -0.56),
                at(0.56, -0.38),
                at(-0.22, 0.40),
                at(-0.40, 0.22),
            ];
            painter.add(egui::Shape::convex_polygon(shaft, color, Stroke::NONE));
            let nib = vec![at(-0.40, 0.22), at(-0.22, 0.40), at(-0.62, 0.62)];
            painter.add(egui::Shape::convex_polygon(nib, color, Stroke::NONE));
            if kind == BtDeviceKind::Presenter {
                painter.circle_filled(at(0.62, -0.62), (r * 0.12).max(1.05), color);
            }
        }
        BtDeviceKind::Speaker => {
            // 蓝牙音箱：立式圆角箱体 + 上高音点 + 下低音圆环
            let body = Rect::from_center_size(center, Vec2::new(r * 1.08, r * 1.54));
            let rad = r * 0.22;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.circle_filled(at(0.0, -0.36), (r * 0.13).max(1.1), color);
            painter.circle_stroke(at(0.0, 0.22), r * 0.28, thin);
            painter.circle_filled(at(0.0, 0.22), (r * 0.095).max(0.95), color);
        }
        BtDeviceKind::Mic => {
            // 无线麦克风：胶囊麦头 + U 形支架 + 底座
            let cap = Rect::from_center_size(at(0.0, -0.24), Vec2::new(r * 0.56, r * 0.88));
            painter.rect_filled(cap, r * 0.28, color);
            stroke_arc(painter, at(0.0, -0.06), r * 0.48, 0.08, PI - 0.08, sw, color);
            painter.line_segment([at(0.0, 0.42), at(0.0, 0.70)], st);
            painter.line_segment([at(-0.34, 0.70), at(0.34, 0.70)], st);
        }
        BtDeviceKind::Gamepad => {
            // 游戏手柄：横向机身 + 十字键 + 右侧按键点
            let body = Rect::from_center_size(at(0.0, -0.02), Vec2::new(r * 1.62, r * 1.02));
            let rad = r * 0.46;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.line_segment([at(-0.48, -0.02), at(-0.18, -0.02)], st);
            painter.line_segment([at(-0.33, -0.17), at(-0.33, 0.13)], st);
            painter.circle_filled(at(0.24, 0.10), (r * 0.105).max(1.0), color);
            painter.circle_filled(at(0.46, -0.10), (r * 0.105).max(1.0), color);
        }
        BtDeviceKind::JoyCon => {
            // Switch Joy-Con：左右分离圆角长柄 + 摇杆圆点
            for side in [-1.0_f32, 1.0] {
                let half = Rect::from_center_size(
                    at(side * 0.38, 0.0),
                    Vec2::new(r * 0.54, r * 1.38),
                );
                let rad = r * 0.24;
                painter.rect_filled(half.shrink(sw * 0.35), rad, soft);
                painter.rect_stroke(half, rad, st, StrokeKind::Inside);
                let stick_y = if side < 0.0 { -0.22 } else { 0.18 };
                painter.circle_filled(at(side * 0.38, stick_y), (r * 0.13).max(1.1), color);
            }
        }
        BtDeviceKind::Watch => {
            // 智能手表：上下独立表带 + 方形圆角表盘 + 右侧表冠（表盘内不透底）
            let top_strap = Rect::from_center_size(at(0.0, -0.64), Vec2::new(r * 0.56, r * 0.34));
            let bot_strap = Rect::from_center_size(at(0.0, 0.64), Vec2::new(r * 0.56, r * 0.34));
            painter.rect_filled(top_strap, r * 0.12, fade_alpha(color, 0.65));
            painter.rect_filled(bot_strap, r * 0.12, fade_alpha(color, 0.65));
            let dial = Rect::from_center_size(center, Vec2::new(r * 0.98, r * 1.02));
            painter.rect_filled(dial.shrink(sw * 0.35), r * 0.24, soft);
            painter.rect_stroke(dial, r * 0.24, st, StrokeKind::Inside);
            painter.line_segment([at(0.58, -0.14), at(0.58, 0.14)], st);
        }
        BtDeviceKind::Band => {
            // 运动手环：细长跑道屏
            let body = Rect::from_center_size(center, Vec2::new(r * 0.66, r * 1.56));
            let rad = r * 0.32;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            let screen = Rect::from_center_size(center, Vec2::new(r * 0.36, r * 0.86));
            painter.rect_filled(screen, r * 0.16, color);
        }
        BtDeviceKind::Health => {
            // 健康监测设备：心电脉冲折线 + 柔和圆环
            painter.circle_stroke(center, r * 0.74, thin);
            painter.add(egui::Shape::line(
                vec![
                    at(-0.56, 0.04),
                    at(-0.26, 0.04),
                    at(-0.12, -0.36),
                    at(0.08, 0.34),
                    at(0.24, -0.10),
                    at(0.56, -0.10),
                ],
                st,
            ));
        }
        BtDeviceKind::Phone => {
            // 智能手机：竖屏边框 + 顶部听筒 + 底部手势条
            let body = Rect::from_center_size(center, Vec2::new(r * 0.96, r * 1.56));
            let rad = r * 0.20;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.line_segment([at(-0.14, -0.54), at(0.14, -0.54)], thin);
            painter.line_segment([at(-0.20, 0.54), at(0.20, 0.54)], thin);
        }
        BtDeviceKind::Tablet => {
            // 平板电脑：横屏圆角框 + 右侧微点
            let body = Rect::from_center_size(center, Vec2::new(r * 1.52, r * 1.12));
            let rad = r * 0.18;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.circle_filled(at(0.56, 0.0), (r * 0.085).max(0.9), color);
        }
        BtDeviceKind::Remote => {
            // 遥控器：竖向机身 + 方向圆环 + 双按键点
            let body = Rect::from_center_size(center, Vec2::new(r * 0.78, r * 1.56));
            let rad = r * 0.22;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.circle_stroke(at(0.0, -0.26), r * 0.19, thin);
            painter.circle_filled(at(-0.15, 0.26), (r * 0.09).max(0.9), color);
            painter.circle_filled(at(0.15, 0.26), (r * 0.09).max(0.9), color);
        }
        BtDeviceKind::Receiver24G => {
            // 2.4GHz USB 无线接收器：金属插头 + 描边机身 + 清晰无线波纹（明暗主题均高对比）
            let plug = Rect::from_center_size(at(0.0, -0.44), Vec2::new(r * 0.62, r * 0.44));
            painter.rect_stroke(plug, r * 0.08, thin, StrokeKind::Inside);
            let body = Rect::from_center_size(at(0.0, 0.22), Vec2::new(r * 0.88, r * 0.94));
            painter.rect_filled(body.shrink(sw * 0.35), r * 0.20, soft);
            painter.rect_stroke(body, r * 0.20, st, StrokeKind::Inside);
            stroke_arc(painter, at(0.0, 0.38), r * 0.34, -2.32, -0.82, thin_sw, color);
            painter.circle_filled(at(0.0, 0.40), (r * 0.09).max(0.9), color);
        }
        BtDeviceKind::Other => {
            // 通用蓝牙符文（纯矢量折线，零字体依赖）
            painter.add(egui::Shape::line(
                vec![
                    at(-0.34, -0.34),
                    at(0.36, 0.32),
                    at(0.0, 0.68),
                    at(0.0, -0.68),
                    at(0.36, -0.32),
                    at(-0.34, 0.34),
                ],
                st,
            ));
        }
    }
}

/// 真无线耳机充电仓纯矢量图标（圆润充电盒轮廓 + 上盖分缝 + 状态指示灯）。
pub fn paint_earbud_case_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    color: Color32,
) {
    let r = radius.max(3.0);
    let sw = (r * 0.16).clamp(1.05, 2.0);
    let thin_sw = (r * 0.12).clamp(0.9, 1.5);
    let st = Stroke::new(sw, color);
    let thin = Stroke::new(thin_sw, fade_alpha(color, 0.78));
    let soft = fade_alpha(color, 0.22);

    let body = Rect::from_center_size(center, Vec2::new(r * 1.44, r * 1.22));
    let rad = r * 0.36;
    painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
    painter.rect_stroke(body, rad, st, StrokeKind::Inside);

    // 盒盖接缝线 + 中央按扣凹槽
    let seam_y = center.y - r * 0.14;
    painter.line_segment(
        [
            Pos2::new(body.left() + sw * 0.55, seam_y),
            Pos2::new(body.right() - sw * 0.55, seam_y),
        ],
        thin,
    );
    let latch = Rect::from_center_size(
        Pos2::new(center.x, seam_y),
        Vec2::new(r * 0.36, (r * 0.12).max(1.2)),
    );
    painter.rect_filled(latch, latch.height() * 0.5, color);

    // 盒身指示灯
    painter.circle_filled(
        Pos2::new(center.x, center.y + r * 0.24),
        (r * 0.105).clamp(1.0, 1.9),
        color,
    );
}
