//! 14-tab precision vector icon system and duo-tone illustration primitives for Paw Panel.

use crate::config::PawTab;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// 严格按线性通道预乘构造半透明色（确保 `r/g/b <= a`），
/// 避免 `Color32::from_rgba_unmultiplied` 的 sRGB 伽马预乘在深色/磨砂主题下产生加法过曝发白。
#[inline]
fn linear_premul(c: Color32, alpha: f32) -> Color32 {
    let f = alpha.clamp(0.0, 1.0);
    let base_a = c.a();
    let a = (base_a as f32 * f).round().clamp(0.0, 255.0) as u8;
    let scale = if base_a > 0 {
        a as f32 / base_a as f32
    } else {
        0.0
    };
    let ch = |v: u8| (v as f32 * scale).round().clamp(0.0, a as f32) as u8;
    Color32::from_rgba_premultiplied(ch(c.r()), ch(c.g()), ch(c.b()), a)
}

/// 顶栏展翼滑动胶囊与设置面板专用精雕矢量图标组（统一 `~1.4px` 光学线宽、充足负空间与微双色调内衬）。
pub(crate) fn paint_tab_vector_icon(
    painter: &egui::Painter,
    tab: PawTab,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let sw = (size * 0.112).clamp(1.12, 1.80);
    let st = Stroke::new(sw, color);
    let soft_st = Stroke::new((sw * 0.90).max(1.0), color);
    let wash = linear_premul(color, 0.08);
    let at = |x: f32, y: f32| center + Vec2::new(x, y) * size;

    match tab {
        PawTab::Music => {
            // 经典双连八分音符：实心符头 + 挺拔双符干 + 倾斜连梁，12pt 一眼即识
            let h1 = at(-0.23, 0.24);
            let h2 = at(0.20, 0.15);
            let hr = size * 0.125;
            painter.circle_filled(h1, hr, color);
            painter.circle_filled(h2, hr, color);
            let s1_x = h1.x + hr * 0.82;
            let s2_x = h2.x + hr * 0.82;
            let top1_y = center.y - size * 0.25;
            let top2_y = center.y - size * 0.36;
            painter.line_segment([Pos2::new(s1_x, h1.y), Pos2::new(s1_x, top1_y)], st);
            painter.line_segment([Pos2::new(s2_x, h2.y), Pos2::new(s2_x, top2_y)], st);
            let beam_h = (sw * 1.28).max(1.5);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(s1_x - sw * 0.45, top1_y),
                    Pos2::new(s2_x + sw * 0.45, top2_y),
                    Pos2::new(s2_x + sw * 0.45, top2_y + beam_h),
                    Pos2::new(s1_x - sw * 0.45, top1_y + beam_h),
                ],
                color,
                Stroke::NONE,
            ));
        }
        PawTab::Todo => {
            // 圆角超椭圆勾选框 + 利落对勾
            let box_r = Rect::from_center_size(center, Vec2::splat(size * 0.80));
            let rad = size * 0.20;
            painter.rect_filled(box_r.shrink(sw * 0.35), rad, wash);
            painter.rect_stroke(box_r, rad, st, StrokeKind::Inside);
            painter.add(egui::Shape::line(
                vec![at(-0.17, 0.02), at(-0.03, 0.16), at(0.21, -0.12)],
                Stroke::new((sw * 1.06).max(1.2), color),
            ));
        }
        PawTab::Water => {
            // 晶透流线水滴（连贯切线轮廓 + 微双色调水芯 + 左下内弧高光，告别实心死黑团块）
            let r = size * 0.29;
            let belly = Pos2::new(center.x, center.y + size * 0.12);
            let tip = Pos2::new(center.x, center.y - size * 0.42);
            let d = (belly.y - tip.y).max(0.5);
            let phi = (r / d).clamp(-0.96, 0.96).acos();
            let mut drop_pts = Vec::with_capacity(20);
            drop_pts.push(tip);
            for i in 0..=16 {
                let b = phi + (TAU - 2.0 * phi) * (i as f32 / 16.0);
                drop_pts.push(Pos2::new(belly.x + r * b.sin(), belly.y - r * b.cos()));
            }
            painter.add(egui::Shape::convex_polygon(drop_pts.clone(), wash, Stroke::NONE));
            painter.add(egui::Shape::closed_line(drop_pts, st));
            let spec_r = r * 0.56;
            let spec_pts: Vec<Pos2> = (0..=6)
                .map(|i| {
                    let a = 1.85 + 0.90 * (i as f32 / 6.0);
                    belly + Vec2::new(spec_r * a.cos(), spec_r * a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(
                spec_pts,
                Stroke::new((sw * 0.78).max(0.95), linear_premul(color, 0.85)),
            ));
        }
        PawTab::Focus => {
            // 精雕番茄计时码表（顶冠按柄 + 斜侧键 + 双针表盘）
            let dial_c = at(0.0, 0.06);
            let r = size * 0.35;
            painter.circle_filled(dial_c, (r - sw * 0.4).max(1.0), wash);
            painter.circle_stroke(dial_c, r, st);
            painter.line_segment([at(-0.13, -0.41), at(0.13, -0.41)], st);
            painter.line_segment([at(0.0, -0.41), Pos2::new(center.x, dial_c.y - r)], soft_st);
            painter.line_segment([at(0.25, -0.19), at(0.34, -0.28)], soft_st);
            painter.add(egui::Shape::line(
                vec![
                    dial_c + Vec2::new(0.0, -r * 0.56),
                    dial_c,
                    dial_c + Vec2::new(r * 0.46, r * 0.26),
                ],
                soft_st,
            ));
        }
        PawTab::Sedentary => {
            // 极简几何座椅侧影：挺直微仰靠背 + 平直坐垫 + 双椅腿与横档（12pt 清晰可读）
            let cushion = Rect::from_min_max(at(-0.20, -0.02), at(0.24, 0.06));
            painter.rect_filled(cushion, size * 0.04, wash);
            // 靠背 + 坐面一笔利落折线
            painter.add(egui::Shape::line(
                vec![at(-0.26, -0.36), at(-0.19, 0.05), at(0.25, 0.05)],
                st,
            ));
            // 前后椅腿
            painter.line_segment([at(-0.19, 0.05), at(-0.24, 0.37)], st);
            painter.line_segment([at(0.22, 0.05), at(0.25, 0.37)], st);
            // 椅腿横撑
            painter.line_segment([at(-0.21, 0.23), at(0.23, 0.23)], soft_st);
        }
        PawTab::Weather => {
            // 经典晴转多云：右上角太阳光芒 + 饱满封闭云朵（严格顺时针圆弧，杜绝反向交叉）
            let sun_c = at(0.19, -0.15);
            let sun_r = size * 0.13;
            let sun_arc: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let a = -2.55 + 3.25 * (i as f32 / 10.0);
                    sun_c + Vec2::new(sun_r * a.cos(), sun_r * a.sin())
                })
                .collect();
            painter.circle_filled(sun_c, (sun_r - sw * 0.35).max(0.8), wash);
            painter.add(egui::Shape::line(sun_arc, soft_st));
            for deg in [-135.0_f32, -90.0, -45.0, 0.0] {
                let a = deg.to_radians();
                let d = Vec2::new(a.cos(), a.sin());
                painter.line_segment(
                    [sun_c + d * (sun_r + size * 0.05), sun_c + d * (sun_r + size * 0.13)],
                    Stroke::new((sw * 0.84).max(0.95), color),
                );
            }
            let mut cloud = Vec::with_capacity(30);
            let push_arc = |pts: &mut Vec<Pos2>, c: Pos2, r: f32, a0: f32, a1: f32, n: usize| {
                for i in 0..=n {
                    let a = a0 + (a1 - a0) * (i as f32 / n as f32);
                    pts.push(c + Vec2::new(r * a.cos(), r * a.sin()));
                }
            };
            // 左云团（底部 FRAC_PI_2 顺时针绕左侧 PI 到顶部 1.5*PI）
            push_arc(&mut cloud, at(-0.22, 0.17), size * 0.13, FRAC_PI_2, 1.5 * PI, 8);
            // 顶主云团（左侧 3.26 顺时针绕顶部到右肩 6.19）
            push_arc(&mut cloud, at(-0.04, 0.06), size * 0.18, 3.26, 6.19, 10);
            // 右云团（上肩 4.48 顺时针绕右侧 TAU 到底部 TAU + FRAC_PI_2）
            push_arc(&mut cloud, at(0.17, 0.17), size * 0.13, 4.48, TAU + FRAC_PI_2, 8);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at(-0.31, 0.28),
                    at(-0.32, 0.10),
                    at(-0.04, -0.10),
                    at(0.27, 0.09),
                    at(0.26, 0.28),
                ],
                wash,
                Stroke::NONE,
            ));
            painter.add(egui::Shape::closed_line(cloud, st));
        }
        PawTab::Calendar => {
            // 双环装订日历页 + 顶栏双色调眉条 + 日期点阵
            let cal_r = Rect::from_center_size(at(0.0, 0.06), Vec2::new(size * 0.80, size * 0.72));
            let rad = (size * 0.16).min(3.5);
            let hdr_r = Rect::from_min_max(
                cal_r.min + Vec2::splat(sw * 0.4),
                Pos2::new(cal_r.max.x - sw * 0.4, cal_r.min.y + size * 0.23),
            );
            let r_u8 = rad.round().clamp(1.0, 8.0) as u8;
            painter.rect_filled(
                hdr_r,
                CornerRadius { nw: r_u8, ne: r_u8, sw: 0, se: 0 },
                wash,
            );
            painter.rect_stroke(cal_r, rad, st, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(cal_r.min.x + sw * 0.5, cal_r.min.y + size * 0.23),
                    Pos2::new(cal_r.max.x - sw * 0.5, cal_r.min.y + size * 0.23),
                ],
                soft_st,
            );
            for dx in [-0.19_f32, 0.19] {
                painter.line_segment([at(dx, -0.39), at(dx, -0.22)], st);
            }
            for (dx, dy) in [(-0.16_f32, 0.08_f32), (0.0, 0.08), (0.16, 0.08), (-0.16, 0.24), (0.0, 0.24)] {
                painter.circle_filled(at(dx, dy), (size * 0.052).max(0.75), color);
            }
        }
        PawTab::Shelf => {
            // 经典文件夹图标：左上折耳标签 + 宽阔文件袋（彻底区别于“下载”箭头）
            let body_fill = Rect::from_min_max(at(-0.40, -0.14), at(0.40, 0.32));
            painter.rect_filled(body_fill.shrink(sw * 0.35), size * 0.08, wash);
            let folder_outline = vec![
                at(-0.40, -0.24),
                at(-0.34, -0.30),
                at(-0.08, -0.30),
                at(0.02, -0.17),
                at(0.35, -0.17),
                at(0.41, -0.11),
                at(0.41, 0.26),
                at(0.35, 0.32),
                at(-0.34, 0.32),
                at(-0.40, 0.26),
            ];
            painter.add(egui::Shape::closed_line(folder_outline, st));
            // 袋口轻量折线，增强层次感
            painter.line_segment([at(-0.38, -0.04), at(0.38, -0.04)], soft_st);
        }
        PawTab::Clipboard => {
            // 顶部留空卡扣剪贴板 + 双行错落摘要线
            let board = Rect::from_center_size(at(0.0, 0.06), Vec2::new(size * 0.72, size * 0.78));
            let rad = size * 0.15;
            painter.rect_filled(board.shrink(sw * 0.35), rad, wash);
            let clip = Rect::from_center_size(
                Pos2::new(center.x, board.min.y),
                Vec2::new(size * 0.34, size * 0.16),
            );
            // 板身在卡扣两侧自然衔接，避免顶边与卡扣叠粗
            let top_y = board.min.y;
            let bot_y = board.max.y;
            let lx = board.min.x;
            let rx = board.max.x;
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(clip.min.x, top_y),
                    Pos2::new(lx + rad * 0.5, top_y),
                    Pos2::new(lx, top_y + rad * 0.5),
                    Pos2::new(lx, bot_y - rad * 0.5),
                    Pos2::new(lx + rad * 0.5, bot_y),
                    Pos2::new(rx - rad * 0.5, bot_y),
                    Pos2::new(rx, bot_y - rad * 0.5),
                    Pos2::new(rx, top_y + rad * 0.5),
                    Pos2::new(rx - rad * 0.5, top_y),
                    Pos2::new(clip.max.x, top_y),
                ],
                st,
            ));
            painter.rect_stroke(clip, size * 0.06, st, StrokeKind::Inside);
            painter.line_segment([at(-0.17, 0.02), at(0.17, 0.02)], soft_st);
            painter.line_segment([at(-0.17, 0.19), at(0.09, 0.19)], soft_st);
        }
        PawTab::Mail => {
            // 圆润信封 + 柔和折角封舌
            let env = Rect::from_center_size(center, Vec2::new(size * 0.86, size * 0.62));
            let rad = size * 0.14;
            painter.rect_filled(env.shrink(sw * 0.35), rad, wash);
            painter.rect_stroke(env, rad, st, StrokeKind::Inside);
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(env.min.x + size * 0.06, env.min.y + size * 0.08),
                    at(-0.04, 0.05),
                    at(0.04, 0.05),
                    Pos2::new(env.max.x - size * 0.06, env.min.y + size * 0.08),
                ],
                soft_st,
            ));
        }
        PawTab::AiQuota => {
            // 无尖角斜接爆炸风险的纯凸多边形 AI 双星芒（未配置 AI 账号或设置页回退使用）
            let paint_star = |c: Pos2, r: f32, waist: f32, col: Color32| {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(c.x - r, c.y),
                        Pos2::new(c.x, c.y - waist),
                        Pos2::new(c.x + r, c.y),
                        Pos2::new(c.x, c.y + waist),
                    ],
                    col,
                    Stroke::NONE,
                ));
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(c.x, c.y - r),
                        Pos2::new(c.x + waist, c.y),
                        Pos2::new(c.x, c.y + r),
                        Pos2::new(c.x - waist, c.y),
                    ],
                    col,
                    Stroke::NONE,
                ));
            };
            let c1 = at(-0.08, 0.06);
            let r1 = size * 0.34;
            paint_star(c1, r1, r1 * 0.30, color);
            let c2 = at(0.28, -0.24);
            let r2 = size * 0.16;
            paint_star(c2, r2, r2 * 0.34, color);
        }
        PawTab::Care => {
            // 舒展四趾 + 三叶心形主掌垫双色调线框肉垫
            let mut pad = Vec::with_capacity(20);
            for i in 0..=8 {
                let a = PI + PI * (i as f32 / 8.0);
                pad.push(at(0.19 * a.cos(), 0.12 + 0.13 * a.sin()));
            }
            for i in 0..=8 {
                let a = PI * (i as f32 / 8.0);
                let dip = 1.0 - 0.18 * (a - FRAC_PI_2).cos().max(0.0);
                pad.push(at(0.24 * a.cos(), 0.19 + 0.17 * dip * a.sin()));
            }
            painter.add(egui::Shape::convex_polygon(
                vec![at(-0.19, 0.12), at(0.0, 0.01), at(0.19, 0.12), at(0.20, 0.31), at(-0.20, 0.31)],
                wash,
                Stroke::NONE,
            ));
            painter.add(egui::Shape::closed_line(pad, soft_st));
            for (dx, dy, tr) in [
                (-0.31_f32, -0.03_f32, 0.088_f32),
                (-0.11, -0.24, 0.095),
                (0.11, -0.24, 0.095),
                (0.31, -0.03, 0.088),
            ] {
                let tc = at(dx, dy);
                painter.circle_filled(tc, size * tr, wash);
                painter.circle_stroke(tc, size * tr, Stroke::new((sw * 0.85).max(0.95), color));
            }
        }
        PawTab::Wireless => {
            // 经典标准蓝牙标识（与电脑/手机系统状态栏一致，无多余波纹，独立线段杜绝尖角毛刺）
            let bt_st = Stroke::new((sw * 1.08).max(1.25), color);
            let cap_r = bt_st.width * 0.48;
            let top = at(0.0, -0.40);
            let bot = at(0.0, 0.40);
            let mid = at(0.0, 0.0);
            let ur = at(0.27, -0.20);
            let lr = at(0.27, 0.20);
            let ul = at(-0.25, -0.20);
            let ll = at(-0.25, 0.20);
            painter.add(egui::Shape::convex_polygon(vec![top, ur, mid], wash, Stroke::NONE));
            painter.add(egui::Shape::convex_polygon(vec![mid, lr, bot], wash, Stroke::NONE));
            for (a, b) in [
                (top, bot),
                (top, ur),
                (ur, ll),
                (ul, lr),
                (lr, bot),
            ] {
                painter.line_segment([a, b], bt_st);
            }
            for p in [top, bot, ur, lr, ul, ll] {
                painter.circle_filled(p, cap_r, color);
            }
        }
        PawTab::Stock => {
            // 连续三根经典日 K 线蜡烛图（长短影线 + 阴阳实体错落排列，直观辨识股市行情）
            let wick_st = Stroke::new((sw * 0.88).max(1.0), color);
            let body_st = Stroke::new((sw * 0.96).max(1.05), color);
            let half_w = 0.095_f32;
            let rad = (size * 0.045).max(0.7);
            // (x_center, wick_top, body_top, body_bot, wick_bot, filled)
            let candles = [
                (-0.31_f32, 0.00_f32, 0.10_f32, 0.31_f32, 0.41_f32, true),
                (0.00_f32, -0.20_f32, -0.09_f32, 0.17_f32, 0.28_f32, false),
                (0.31_f32, -0.42_f32, -0.31_f32, -0.04_f32, 0.08_f32, true),
            ];
            for (cx, wt, bt, bb, wb, filled) in candles {
                painter.line_segment([at(cx, wt), at(cx, bt)], wick_st);
                painter.line_segment([at(cx, bb), at(cx, wb)], wick_st);
                let rect = Rect::from_min_max(at(cx - half_w, bt), at(cx + half_w, bb));
                if filled {
                    painter.rect_filled(rect, rad, color);
                } else {
                    painter.rect_filled(rect, rad, wash);
                    painter.rect_stroke(rect, rad, body_st, StrokeKind::Inside);
                }
            }
        }
        PawTab::Perf => {
            // 系统性能实时脉搏仪（圆角外框 + 锐利心电/负载折线）
            let box_r = Rect::from_min_max(at(-0.42, -0.36), at(0.42, 0.36));
            let rad = (size * 0.14).max(1.6);
            painter.rect_filled(box_r, rad, wash);
            painter.rect_stroke(box_r, rad, Stroke::new((sw * 0.92).max(1.0), color), StrokeKind::Inside);
            let pts = vec![
                at(-0.34, 0.04),
                at(-0.16, 0.04),
                at(-0.06, -0.22),
                at(0.08, 0.22),
                at(0.18, -0.06),
                at(0.34, -0.06),
            ];
            painter.add(egui::Shape::line(pts, Stroke::new((sw * 1.05).max(1.15), color)));
        }
        PawTab::Toolbox => {
            // 2×2 百宝袋四宫格小工具图标（三枚圆角格 + 右上角点亮工具格，清爽直观且与其余 14 枚风格统一）
            let box_st = Stroke::new((sw * 0.98).max(1.05), color);
            let rad = (size * 0.10).max(1.2);
            let cells = [
                (-0.38_f32, -0.38_f32, -0.05_f32, -0.05_f32, false),
                (0.05_f32, -0.38_f32, 0.38_f32, -0.05_f32, true),
                (-0.38_f32, 0.05_f32, -0.05_f32, 0.38_f32, false),
                (0.05_f32, 0.05_f32, 0.38_f32, 0.38_f32, false),
            ];
            for (x0, y0, x1, y1, filled) in cells {
                let rect = Rect::from_min_max(at(x0, y0), at(x1, y1));
                if filled {
                    painter.rect_filled(rect, rad, color);
                } else {
                    painter.rect_filled(rect, rad, wash);
                    painter.rect_stroke(rect, rad, box_st, StrokeKind::Inside);
                }
            }
        }
    }
}

/// 底部 Dock 专用 Kiro 单色幽灵矢量图标：与其余 13 枚 Dock 图标严格共享同一单色线框 + 柔色内衬（`wash`）视觉语言，
/// 彻底去除紫色实心方块底板，同时保留 Kiro 标志性的圆顶幽灵轮廓、三波浪裙摆与竖椭圆双眼。
pub(super) fn paint_kiro_dock_monochrome(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let sw = (size * 0.112).clamp(1.12, 1.80);
    let st = Stroke::new(sw, color);
    let wash = linear_premul(color, 0.08);
    // 将 kiro.svg（viewBox 96×96，幽灵主体 x∈[23,73]、y∈[16,80]）等比映射到 ~0.82*size 光学盒内
    let k = 0.82 / 64.0;
    let map = |sx: f32, sy: f32| {
        Pos2::new(
            center.x + (sx - 48.0) * k * size,
            center.y + (sy - 48.0) * k * size,
        )
    };
    let cubic = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32| {
        let u = 1.0 - t;
        let x = u * u * u * p0.0
            + 3.0 * u * u * t * p1.0
            + 3.0 * u * t * t * p2.0
            + t * t * t * p3.0;
        let y = u * u * u * p0.1
            + 3.0 * u * u * t * p1.1
            + 3.0 * u * t * t * p2.1
            + t * t * t * p3.1;
        map(x, y)
    };

    // 1. 圆顶主躯干（严格凸多边形）填充半透明柔衬 wash
    let mut dome = Vec::with_capacity(22);
    for i in 0..=10 {
        dome.push(cubic(
            (23.0, 54.0),
            (23.0, 28.5),
            (33.3, 16.0),
            (48.0, 16.0),
            i as f32 / 10.0,
        ));
    }
    for i in 1..=10 {
        dome.push(cubic(
            (48.0, 16.0),
            (62.7, 16.0),
            (73.0, 28.5),
            (73.0, 54.0),
            i as f32 / 10.0,
        ));
    }
    let mut body_fill = dome.clone();
    body_fill.push(map(73.0, 73.0));
    body_fill.push(map(23.0, 73.0));
    painter.add(egui::Shape::convex_polygon(body_fill, wash, Stroke::NONE));

    // 三枚底部柔波浪裙摆（严格凸瓣补色 + 光滑余弦波轮廓，杜绝尖角斜接毛刺）
    let wave_w = 50.0 / 3.0;
    for wave in 0..3 {
        let x_hi = 73.0 - (wave as f32) * wave_w;
        let x_mid = x_hi - wave_w * 0.5;
        let x_lo = x_hi - wave_w;
        painter.add(egui::Shape::convex_polygon(
            vec![
                map(x_hi - 2.6, 73.0),
                map(x_mid + 4.0, 76.6),
                map(x_mid, 79.8),
                map(x_mid - 4.0, 76.6),
                map(x_lo + 2.6, 73.0),
            ],
            wash,
            Stroke::NONE,
        ));
    }

    let mut outline = dome;
    let hem_steps = 24usize;
    for i in 0..=hem_steps {
        let u = i as f32 / hem_steps as f32;
        let sx = 73.0 - 50.0 * u;
        let sy = 76.6 - 3.6 * (3.0 * TAU * u).cos();
        outline.push(map(sx, sy));
    }
    painter.add(egui::Shape::closed_line(outline, st));

    // 2. 两颗标志性竖椭圆小眼（严格采用单色前景色 color）
    let eye_w = (size * 0.098).clamp(1.25, 2.2);
    let eye_h = (size * 0.175).clamp(2.0, 3.6);
    for ex in [41.5_f32, 56.0] {
        let eye = Rect::from_center_size(map(ex, 40.5), Vec2::new(eye_w, eye_h));
        painter.rect_filled(eye, eye_w * 0.5, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_valid_linear_premul(col: Color32, context: &str) {
        assert!(
            col.r() <= col.a() && col.g() <= col.a() && col.b() <= col.a(),
            "{context}: 非法超预乘通道（会导致深色/磨砂主题加法过曝发白）: rgba=({}, {}, {}, {})",
            col.r(),
            col.g(),
            col.b(),
            col.a()
        );
    }

    fn collect_shapes<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => {
                for item in v {
                    collect_shapes(item, out);
                }
            }
            other => out.push(other),
        }
    }

    #[test]
    fn dock_vector_icons_and_kiro_never_emit_overexposed_premul_fills_on_dark_themes() {
        let silver = Color32::from_rgb(218, 224, 234);
        let wash = linear_premul(silver, 0.08);
        assert_valid_linear_premul(wash, "linear_premul(silver, 0.08)");
        assert!(wash.a() > 0 && wash.a() <= 24, "wash alpha should stay subtle: {wash:?}");
        assert_valid_linear_premul(linear_premul(silver, 0.85), "linear_premul(silver, 0.85)");
        assert_valid_linear_premul(linear_premul(Color32::WHITE, 0.08), "linear_premul(WHITE, 0.08)");

        let ctx = egui::Context::default();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 120.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let p = ui.painter();
                        for (idx, tab) in PawTab::ALL.iter().enumerate() {
                            let c = Pos2::new(20.0 + idx as f32 * 24.0, 32.0);
                            paint_tab_vector_icon(p, *tab, c, 14.4, silver);
                        }
                        paint_kiro_dock_monochrome(p, Pos2::new(380.0, 32.0), 14.4, silver);
                    });
            },
        );

        let mut flat = Vec::new();
        for entry in &out.shapes {
            collect_shapes(&entry.shape, &mut flat);
        }

        let mut checked_fills = 0usize;
        let mut checked_semi_fills = 0usize;
        for shape in flat {
            match shape {
                egui::Shape::Rect(r) => {
                    if r.fill != Color32::TRANSPARENT {
                        checked_fills += 1;
                        if r.fill.a() < 255 {
                            checked_semi_fills += 1;
                        }
                        assert_valid_linear_premul(r.fill, "Shape::Rect fill");
                    }
                    if r.stroke.color != Color32::TRANSPARENT {
                        assert_valid_linear_premul(r.stroke.color, "Shape::Rect stroke");
                    }
                }
                egui::Shape::Circle(c) => {
                    if c.fill != Color32::TRANSPARENT {
                        checked_fills += 1;
                        if c.fill.a() < 255 {
                            checked_semi_fills += 1;
                        }
                        assert_valid_linear_premul(c.fill, "Shape::Circle fill");
                    }
                    if c.stroke.color != Color32::TRANSPARENT {
                        assert_valid_linear_premul(c.stroke.color, "Shape::Circle stroke");
                    }
                }
                egui::Shape::Path(p) => {
                    if p.fill != Color32::TRANSPARENT {
                        checked_fills += 1;
                        if p.fill.a() < 255 {
                            checked_semi_fills += 1;
                        }
                        assert_valid_linear_premul(p.fill, "Shape::Path fill");
                    }
                }
                egui::Shape::LineSegment { stroke, .. }
                    if stroke.color != Color32::TRANSPARENT =>
                {
                    assert_valid_linear_premul(stroke.color, "Shape::LineSegment stroke");
                }
                _ => {}
            }
        }
        assert!(checked_fills >= 14, "expected vector icon fills to be checked, got {checked_fills}");
        assert!(
            checked_semi_fills >= 10,
            "expected translucent inner wash fills to be checked, got {checked_semi_fills}"
        );
    }
}
