use super::{BubbleAction, BubbleKind};
use crate::pet::jb6_book::FRAME_SIZE;
use crate::ui::theme::{
    paint_crisp_galley, paint_paw_icon, tfont, Surface, TypeRole, BORDER_SOFT, CARAMEL, COCOA_TEXT,
    CREAM_CARD, SAPPHIRE, SAPPHIRE_LIGHT,
};
use eframe::egui::{self, epaint, Color32, ColorImage, Pos2, Rect, Stroke, StrokeKind, Vec2};

pub(super) fn cat_texture_image(rgba: &[u8], sharpen: bool) -> ColorImage {
    if !sharpen {
        return ColorImage::from_rgba_premultiplied([FRAME_SIZE, FRAME_SIZE], rgba);
    }
    let stride = FRAME_SIZE * 4;
    let pixels = rgba
        .as_chunks::<4>().0.iter()
        .enumerate()
        .map(|(index, px)| {
            let alpha = px[3];
            let (x, y) = (index % FRAME_SIZE, index / FRAME_SIZE);
            if alpha < 240 || x == 0 || y == 0 || x + 1 == FRAME_SIZE || y + 1 == FRAME_SIZE {
                return Color32::from_rgba_premultiplied(px[0], px[1], px[2], alpha);
            }
            let offset = index * 4;
            let neighbors = [offset - 4, offset + 4, offset - stride, offset + stride];
            // Enhance facial and coat detail inside the silhouette. Keep antialiased fur edges intact.
            if neighbors.iter().any(|&neighbor| rgba[neighbor + 3] < 240) {
                return Color32::from_rgba_premultiplied(px[0], px[1], px[2], alpha);
            }
            let sharpen = |channel: usize| {
                let center = i16::from(px[channel]);
                let sum: i16 = neighbors
                    .iter()
                    .map(|&neighbor| i16::from(rgba[neighbor + channel]))
                    .sum();
                (center + ((center * 4 - sum) / 6).clamp(-18, 18)).clamp(0, i16::from(alpha)) as u8
            };
            Color32::from_rgba_premultiplied(sharpen(0), sharpen(1), sharpen(2), alpha)
        })
        .collect();
    ColorImage {
        size: [FRAME_SIZE, FRAME_SIZE],
        pixels,
    }
}

// ==================== 按需道具透明度插值与猫窝前缘遮罩网格 ====================

#[inline]
pub(super) fn step_prop_alpha(cur: &mut f32, want: bool, dt: f32) -> bool {
    let target = if want { 1.0 } else { 0.0 };
    let rate = if want { 11.0 } else { 8.5 };
    let next = *cur + (target - *cur) * (1.0 - (-dt * rate).exp());
    if (target - next).abs() < 0.008 {
        let changed = (*cur - target).abs() > 1e-4;
        *cur = target;
        changed
    } else {
        *cur = next;
        true
    }
}

#[inline]
fn premul_tint(alpha: f32) -> Color32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_premultiplied(a, a, a, a)
}

#[inline]
pub(super) fn scale_color_alpha(c: Color32, alpha: f32) -> Color32 {
    let s = alpha.clamp(0.0, 1.0);
    Color32::from_rgba_premultiplied(
        (c.r() as f32 * s).round() as u8,
        (c.g() as f32 * s).round() as u8,
        (c.b() as f32 * s).round() as u8,
        (c.a() as f32 * s).round() as u8,
    )
}

pub(super) fn paint_bed_front_rim_mesh(
    painter: &egui::Painter,
    tex_id: egui::TextureId,
    bed_rect: Rect,
    alpha: f32,
) {
    // 原版 MainWindow.xaml 裁剪路径：M0,49 Q123,112 246,49 L246,100 L0,100 Z (基于 246x100)
    const SEGMENTS: usize = 16;
    let tint = premul_tint(alpha);
    let mut mesh = epaint::Mesh::with_texture(tex_id);
    for i in 0..=SEGMENTS {
        let t = i as f32 / SEGMENTS as f32;
        let one_minus = 1.0 - t;
        let local_y_top =
            one_minus * one_minus * 49.0 + 2.0 * one_minus * t * 112.0 + t * t * 49.0;
        let v_top = (local_y_top / 100.0).clamp(0.0, 1.0);

        let x = bed_rect.min.x + t * bed_rect.width();
        let y_top = bed_rect.min.y + v_top * bed_rect.height();
        let y_bot = bed_rect.max.y;

        let base = mesh.vertices.len() as u32;
        mesh.vertices.push(epaint::Vertex {
            pos: Pos2::new(x, y_top),
            uv: Pos2::new(t, v_top),
            color: tint,
        });
        mesh.vertices.push(epaint::Vertex {
            pos: Pos2::new(x, y_bot),
            uv: Pos2::new(t, 1.0),
            color: tint,
        });

        if i > 0 {
            let prev = base - 2;
            mesh.indices.extend_from_slice(&[
                prev,
                prev + 1,
                base,
                base,
                prev + 1,
                base + 1,
            ]);
        }
    }
    painter.add(epaint::Shape::mesh(mesh));
}

/// 绘制任意旋转角度的浮点纹理四边形（用于屏幕贴边斜探头，保持亚像素绒毛边缘柔和）。
pub(super) fn paint_rotated_quad(
    painter: &egui::Painter,
    tex_id: egui::TextureId,
    verts: [(Pos2, Pos2); 4],
) {
    let mut mesh = epaint::Mesh::with_texture(tex_id);
    let c = Color32::WHITE;
    for (pos, uv) in verts {
        mesh.vertices.push(epaint::Vertex { pos, uv, color: c });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(epaint::Shape::mesh(mesh));
}

/// 使用原始浮点顶点 `Mesh` 绘制纹理四边形，绕过 `egui` 默认 `round_rects_to_pixels` 的整像素跳格吸附，
/// 让进宝走动与加减速位移在亚像素级别保持丝滑双线性插值。
pub(super) fn paint_subpixel_quad(painter: &egui::Painter, tex_id: egui::TextureId, rect: Rect) {
    paint_subpixel_quad_alpha(painter, tex_id, rect, 1.0);
}

/// 只在碗口范围内露出嘴部，保留前缘遮挡。
pub(super) fn paint_muzzle_in_opening(
    painter: &egui::Painter,
    cat_tex: egui::TextureId,
    cat_rect: Rect,
    opening: Rect,
    muzzle_source: Rect,
    alpha: f32,
) {
    let clip = painter.clip_rect().intersect(opening);
    if !clip.is_positive() || cat_rect.width() <= 0.0 || cat_rect.height() <= 0.0 {
        return;
    }
    const SEGMENTS: usize = 20;
    let center_uv = (muzzle_source.center().to_vec2() / 256.0).to_pos2();
    let radii_uv = muzzle_source.size() / 512.0;
    let mut mesh = epaint::Mesh::with_texture(cat_tex);
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let solid = Color32::from_rgba_premultiplied(a, a, a, a);
    let vertex = |uv: Pos2, color: Color32| epaint::Vertex {
        pos: Pos2::new(
            cat_rect.min.x + uv.x * cat_rect.width(),
            cat_rect.min.y + uv.y * cat_rect.height(),
        ),
        uv,
        color,
    };
    mesh.vertices.push(vertex(center_uv, solid));
    for (scale, color) in [(0.72, solid), (1.0, Color32::TRANSPARENT)] {
        for i in 0..SEGMENTS {
            let angle = std::f32::consts::TAU * i as f32 / SEGMENTS as f32;
            let uv = Pos2::new(
                center_uv.x + radii_uv.x * scale * angle.cos(),
                center_uv.y + radii_uv.y * scale * angle.sin(),
            );
            mesh.vertices.push(vertex(uv, color));
        }
    }
    for i in 0..SEGMENTS {
        let next = (i + 1) % SEGMENTS;
        let inner = 1 + i as u32;
        let inner_next = 1 + next as u32;
        let outer = 1 + SEGMENTS as u32 + i as u32;
        let outer_next = 1 + SEGMENTS as u32 + next as u32;
        mesh.indices.extend_from_slice(&[0, inner, inner_next]);
        mesh.indices
            .extend_from_slice(&[inner, outer, outer_next, inner, outer_next, inner_next]);
    }
    painter.with_clip_rect(clip).add(epaint::Shape::mesh(mesh));
}

pub(super) fn paint_subpixel_quad_alpha(
    painter: &egui::Painter,
    tex_id: egui::TextureId,
    rect: Rect,
    alpha: f32,
) {
    let mut mesh = epaint::Mesh::with_texture(tex_id);
    let c = premul_tint(alpha);
    mesh.vertices.push(epaint::Vertex {
        pos: rect.left_top(),
        uv: Pos2::new(0.0, 0.0),
        color: c,
    });
    mesh.vertices.push(epaint::Vertex {
        pos: rect.right_top(),
        uv: Pos2::new(1.0, 0.0),
        color: c,
    });
    mesh.vertices.push(epaint::Vertex {
        pos: rect.right_bottom(),
        uv: Pos2::new(1.0, 1.0),
        color: c,
    });
    mesh.vertices.push(epaint::Vertex {
        pos: rect.left_bottom(),
        uv: Pos2::new(0.0, 1.0),
        color: c,
    });
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(epaint::Shape::mesh(mesh));
}

// ==================== 矢量精绘：通知卡片分类小图标 ====================

pub(super) fn paint_bubble_kind_icon(
    painter: &egui::Painter,
    center: Pos2,
    s: f32,
    kind: BubbleKind,
    action: &Option<BubbleAction>,
) {
    let brand_icon = match action {
        Some(BubbleAction::OpenMessenger(Some(unread))) => Some(unread.client.into()),
        Some(BubbleAction::OpenCalendar(
            crate::assist::calendar::MeetingProvider::TencentMeeting,
        )) => Some(crate::ui::theme::PawBagIcon::TencentMeeting),
        _ => None,
    };
    if let Some(icon) = brand_icon {
        crate::ui::theme::paint_semantic_event_badge(painter, center, 8.4 * s, icon, 1.0, false);
        return;
    }
    let (accent, soft_bg, _) = kind.style();
    let rad = 8.4 * s;
    painter.circle_filled(center, rad, soft_bg);
    painter.circle_stroke(center, rad, Stroke::new(1.0 * s, accent.gamma_multiply(0.55)));

    match kind {
        BubbleKind::Messenger => {
            // 迷你圆角对话泡泡 + 两颗未读圆点
            let r = Rect::from_center_size(
                center - Vec2::new(0.0, 0.5 * s),
                Vec2::new(9.2 * s, 6.8 * s),
            );
            painter.rect_filled(r, 3.0 * s, accent);
            let tail = vec![
                Pos2::new(r.min.x + 2.0 * s, r.max.y - 0.6 * s),
                Pos2::new(r.min.x + 4.8 * s, r.max.y - 0.6 * s),
                Pos2::new(r.min.x + 1.8 * s, r.max.y + 2.0 * s),
            ];
            painter.add(epaint::Shape::convex_polygon(tail, accent, Stroke::NONE));
            for dx in [-1.8f32, 1.8] {
                painter.circle_filled(
                    r.center() + Vec2::new(dx * s, 0.0),
                    0.95 * s,
                    CREAM_CARD,
                );
            }
        }
        BubbleKind::Hydration => {
            // 饱满蓝宝石水滴轮廓 + 高光点
            let top = center + Vec2::new(0.0, -4.6 * s);
            let bot_c = center + Vec2::new(0.0, 1.4 * s);
            painter.circle_filled(bot_c, 3.4 * s, accent);
            let tip = vec![
                top,
                bot_c + Vec2::new(-3.2 * s, -0.6 * s),
                bot_c + Vec2::new(3.2 * s, -0.6 * s),
            ];
            painter.add(epaint::Shape::convex_polygon(tip, accent, Stroke::NONE));
            painter.circle_filled(bot_c + Vec2::new(-1.1 * s, -0.2 * s), 0.9 * s, CREAM_CARD);
        }
        BubbleKind::Sedentary => {
            // 舒展双弧线与中心圆点（伸展放松）
            painter.circle_filled(center + Vec2::new(0.0, -2.5 * s), 1.6 * s, accent);
            painter.line_segment(
                [
                    center + Vec2::new(-4.0 * s, 0.8 * s),
                    center + Vec2::new(0.0, -0.6 * s),
                ],
                Stroke::new(1.5 * s, accent),
            );
            painter.line_segment(
                [
                    center + Vec2::new(0.0, -0.6 * s),
                    center + Vec2::new(4.0 * s, 0.8 * s),
                ],
                Stroke::new(1.5 * s, accent),
            );
            painter.line_segment(
                [
                    center + Vec2::new(-2.4 * s, 4.0 * s),
                    center + Vec2::new(0.0, 0.6 * s),
                ],
                Stroke::new(1.5 * s, accent),
            );
            painter.line_segment(
                [
                    center + Vec2::new(0.0, 0.6 * s),
                    center + Vec2::new(2.4 * s, 4.0 * s),
                ],
                Stroke::new(1.5 * s, accent),
            );
        }
        BubbleKind::Focus => {
            // 番茄钟表盘与指针
            painter.circle_stroke(
                center + Vec2::new(0.0, 0.4 * s),
                4.2 * s,
                Stroke::new(1.3 * s, accent),
            );
            painter.line_segment(
                [
                    center + Vec2::new(0.0, 0.4 * s),
                    center + Vec2::new(0.0, -2.2 * s),
                ],
                Stroke::new(1.3 * s, accent),
            );
            painter.line_segment(
                [
                    center + Vec2::new(0.0, 0.4 * s),
                    center + Vec2::new(2.1 * s, 1.5 * s),
                ],
                Stroke::new(1.3 * s, accent),
            );
        }
        BubbleKind::Otp => {
            // 钥匙扣验证盾/锁徽章
            let body = Rect::from_center_size(
                center + Vec2::new(0.0, 1.4 * s),
                Vec2::new(7.4 * s, 5.4 * s),
            );
            painter.rect_filled(body, 1.5 * s, accent);
            painter.circle_stroke(
                center + Vec2::new(0.0, -1.6 * s),
                2.2 * s,
                Stroke::new(1.25 * s, accent),
            );
            painter.circle_filled(body.center(), 1.0 * s, CREAM_CARD);
        }
        BubbleKind::Bluetooth
        | BubbleKind::Volume
        | BubbleKind::CapsLock
        | BubbleKind::NumLock
        | BubbleKind::ImeSwitch
        | BubbleKind::PrivacyMic
        | BubbleKind::PrivacyCam
        | BubbleKind::Network
        | BubbleKind::Power
        | BubbleKind::AudioDevice
        | BubbleKind::UsbDevice
        | BubbleKind::DisplayChange => {
            use crate::ui::theme::{paint_semantic_event_badge, PawBagIcon};
            let icon = match kind {
                BubbleKind::Bluetooth => PawBagIcon::Bluetooth,
                BubbleKind::Volume | BubbleKind::AudioDevice => PawBagIcon::Volume,
                BubbleKind::ImeSwitch => PawBagIcon::ImeSwitch,
                BubbleKind::PrivacyMic => PawBagIcon::Microphone,
                BubbleKind::PrivacyCam => PawBagIcon::Camera,
                BubbleKind::Network => PawBagIcon::Network,
                BubbleKind::Power => PawBagIcon::Power,
                BubbleKind::UsbDevice => PawBagIcon::Usb,
                BubbleKind::DisplayChange => PawBagIcon::Display,
                _ => PawBagIcon::CapsLock,
            };
            paint_semantic_event_badge(painter, center, rad, icon, 1.0, false);
        }
        BubbleKind::Battery => {
            // 外设电池警告图标
            let bat = Rect::from_center_size(
                center - Vec2::new(0.7 * s, 0.0),
                Vec2::new(8.2 * s, 5.2 * s),
            );
            painter.rect_stroke(bat, 1.2 * s, Stroke::new(1.2 * s, accent), StrokeKind::Inside);
            painter.rect_filled(
                Rect::from_min_size(bat.min + Vec2::splat(1.3 * s), Vec2::new(2.3 * s, 2.6 * s)),
                0.5 * s,
                accent,
            );
            painter.rect_filled(
                Rect::from_center_size(
                    Pos2::new(bat.max.x + 1.1 * s, bat.center().y),
                    Vec2::new(1.4 * s, 2.4 * s),
                ),
                0.4 * s,
                accent,
            );
        }
        BubbleKind::Weather => {
            // 晴雨关怀小云朵
            painter.circle_filled(center + Vec2::new(2.2 * s, -2.0 * s), 2.1 * s, CARAMEL);
            painter.circle_filled(center + Vec2::new(-1.6 * s, 0.6 * s), 2.4 * s, accent);
            painter.circle_filled(center + Vec2::new(1.4 * s, 0.8 * s), 2.1 * s, accent);
            painter.rect_filled(
                Rect::from_min_max(
                    center + Vec2::new(-3.8 * s, 0.5 * s),
                    center + Vec2::new(3.4 * s, 3.0 * s),
                ),
                1.4 * s,
                accent,
            );
        }
        BubbleKind::OffWork => {
            // 回家小屋屋顶剪影
            let roof = vec![
                center + Vec2::new(0.0, -4.4 * s),
                center + Vec2::new(-4.6 * s, -0.2 * s),
                center + Vec2::new(4.6 * s, -0.2 * s),
            ];
            painter.add(epaint::Shape::convex_polygon(roof, accent, Stroke::NONE));
            painter.rect_filled(
                Rect::from_min_max(
                    center + Vec2::new(-3.2 * s, -0.4 * s),
                    center + Vec2::new(3.2 * s, 3.8 * s),
                ),
                1.0 * s,
                accent,
            );
        }
        BubbleKind::Calendar => {
            let cal_r = Rect::from_center_size(
                center + Vec2::new(0.0, 0.5 * s),
                Vec2::new(8.2 * s, 7.2 * s),
            );
            painter.rect_stroke(
                cal_r,
                1.4 * s,
                Stroke::new(1.2 * s, accent),
                StrokeKind::Inside,
            );
            painter.line_segment(
                [
                    Pos2::new(cal_r.left() + 0.8 * s, cal_r.top() + 2.3 * s),
                    Pos2::new(cal_r.right() - 0.8 * s, cal_r.top() + 2.3 * s),
                ],
                Stroke::new(1.0 * s, accent),
            );
            painter.circle_filled(center + Vec2::new(0.0, 1.8 * s), 1.2 * s, accent);
        }
        BubbleKind::Todo => {
            // 极简圆角待办勾选框 + 利落对勾
            let box_r = Rect::from_center_size(center, Vec2::splat(7.8 * s));
            painter.rect_stroke(
                box_r,
                1.8 * s,
                Stroke::new(1.25 * s, accent),
                StrokeKind::Inside,
            );
            painter.add(epaint::Shape::line(
                vec![
                    center + Vec2::new(-2.1 * s, 0.2 * s),
                    center + Vec2::new(-0.4 * s, 1.9 * s),
                    center + Vec2::new(2.4 * s, -1.6 * s),
                ],
                Stroke::new(1.45 * s, accent),
            ));
        }
        BubbleKind::AiSession => {
            // 四角星芒 + 右上小星点，表达 AI 会话智能运转与就绪反馈
            let v_diamond = vec![
                center + Vec2::new(0.0, -4.6 * s),
                center + Vec2::new(1.5 * s, 0.0),
                center + Vec2::new(0.0, 4.6 * s),
                center + Vec2::new(-1.5 * s, 0.0),
            ];
            let h_diamond = vec![
                center + Vec2::new(-4.6 * s, 0.0),
                center + Vec2::new(0.0, -1.5 * s),
                center + Vec2::new(4.6 * s, 0.0),
                center + Vec2::new(0.0, 1.5 * s),
            ];
            painter.add(epaint::Shape::convex_polygon(v_diamond, accent, Stroke::NONE));
            painter.add(epaint::Shape::convex_polygon(h_diamond, accent, Stroke::NONE));
            painter.circle_filled(center, 0.75 * s, CREAM_CARD);
            painter.circle_filled(center + Vec2::new(3.2 * s, -3.2 * s), 0.95 * s, accent);
        }
        BubbleKind::Care | BubbleKind::Companion => {
            paint_paw_icon(painter, center, 0.85 * s, accent);
        }
    }
}

// ==================== 矢量精绘：按需浮现奶油陶瓷水杯 ====================

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_ceramic_mug(
    painter: &egui::Painter,
    rect: Rect,
    cups: u32,
    goal: u32,
    t: f32,
    hovered: bool,
    alpha: f32,
    ui_s: f32,
) {
    let body = Rect::from_min_max(
        Pos2::new(rect.min.x + 2.0, rect.min.y + 10.0),
        Pos2::new(rect.max.x - 9.0, rect.max.y),
    );
    let handle_c = Pos2::new(body.max.x + 1.5, body.center().y + 1.0);
    painter.circle_stroke(
        handle_c,
        6.8,
        Stroke::new(
            3.2_f32,
            scale_color_alpha(Color32::from_rgb(244, 235, 222), alpha),
        ),
    );
    painter.circle_stroke(
        handle_c,
        8.2,
        Stroke::new(1.0_f32, scale_color_alpha(BORDER_SOFT, alpha)),
    );

    painter.rect_filled(body, 6.0, scale_color_alpha(CREAM_CARD, alpha));

    let ratio = (cups as f32 / goal.max(1) as f32).clamp(0.12, 1.0);
    let inner = body.shrink(3.2);
    let water_h = inner.height() * ratio;
    let water_rect = Rect::from_min_max(
        Pos2::new(inner.min.x, inner.max.y - water_h),
        inner.max,
    );
    painter.rect_filled(
        water_rect,
        4.0,
        scale_color_alpha(Color32::from_rgba_unmultiplied(104, 168, 222, 185), alpha),
    );

    painter.rect_stroke(
        body,
        6.0,
        Stroke::new(
            if hovered { 1.5 } else { 1.1_f32 },
            scale_color_alpha(if hovered { CARAMEL } else { BORDER_SOFT }, alpha),
        ),
        StrokeKind::Inside,
    );
    paint_paw_icon(
        painter,
        Pos2::new(body.center().x, body.center().y + 2.0),
        0.65,
        scale_color_alpha(Color32::from_rgba_unmultiplied(200, 130, 70, 165), alpha),
    );

    for i in 0..2 {
        let phase = t * 1.8 + i as f32 * 1.7;
        let sx = body.center().x - 4.0 + i as f32 * 8.0 + phase.sin() * 1.6;
        let p0 = Pos2::new(sx, body.min.y - 2.0);
        let p1 = Pos2::new(sx - phase.cos() * 1.8, body.min.y - 8.5);
        painter.line_segment(
            [p0, p1],
            Stroke::new(
                1.3_f32,
                scale_color_alpha(Color32::from_rgba_unmultiplied(255, 250, 244, 155), alpha),
            ),
        );
    }

    if hovered || cups > 0 {
        let m_s = ui_s.min(1.30);
        let lbl = format!("{cups}/{goal}");
        let g = painter.layout_no_wrap(
            lbl,
            tfont(Surface::Stage, TypeRole::Caption, m_s),
            scale_color_alpha(COCOA_TEXT, alpha),
        );
        let badge_size = g.size() + Vec2::new(9.0 * m_s, 3.5 * m_s);
        let r_rad = badge_size.y * 0.5;
        let badge = Rect::from_center_size(Pos2::new(body.center().x, rect.min.y + 1.0), badge_size);
        painter.rect_filled(badge, r_rad, scale_color_alpha(SAPPHIRE_LIGHT, alpha));
        painter.rect_stroke(
            badge,
            r_rad,
            Stroke::new(1.0 * m_s, scale_color_alpha(SAPPHIRE, alpha)),
            StrokeKind::Inside,
        );
        paint_crisp_galley(
            painter,
            badge.center() - g.size() * 0.5,
            g,
            scale_color_alpha(SAPPHIRE, alpha),
        );
    }
}
