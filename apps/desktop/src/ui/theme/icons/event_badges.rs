use super::brand_cutout::paint_brand_icon;
use super::cushion_sphere::{paint_rotated_box, rot_v};
use super::paint_paw_icon;
use super::super::palettes::{active_desktop_skin, with_alpha_scaled};
use super::super::{
    CARAMEL, CARAMEL_LIGHT, CORAL_LIGHT, CORAL_WARN, SAGE, SAGE_LIGHT, SAPPHIRE, SAPPHIRE_LIGHT,
};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// 百宝袋入口当前呈现的事件图标类型（空闲时为 `Paw`，有可靠事件时切为高辨识度对应图标）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PawBagIcon {
    #[default]
    Paw,
    WeChat,
    Qq,
    WeCom,
    Feishu,
    DingTalk,
    Message,
    Calendar,
    TencentMeeting,
    Todo,
    Battery,
    Bluetooth,
    Volume,
    CapsLock,
    ImeSwitch,
    Microphone,
    Camera,
    Network,
    Power,
    Usb,
    Display,
    Focus,
    Ai,
    Weather,
    OffWork,
    Water,
    Sedentary,
    Mail,
    Care,
}

impl PawBagIcon {
    pub fn safe_label(self) -> &'static str {
        self.safe_label_for(crate::ui::i18n::AppLocale::ZhCn)
    }

    pub fn safe_label_for(self, locale: crate::ui::i18n::AppLocale) -> &'static str {
        use crate::ui::i18n::l_loc;
        match self {
            Self::Paw => l_loc(locale, "猫爪百宝袋", "Paw Bag"),
            Self::WeChat => l_loc(locale, "微信有新提醒", "New WeChat alert"),
            Self::Qq => l_loc(locale, "QQ有新提醒", "New QQ alert"),
            Self::WeCom => l_loc(locale, "企业微信有新提醒", "New WeCom alert"),
            Self::Feishu => l_loc(locale, "飞书有新提醒", "New Feishu alert"),
            Self::DingTalk => l_loc(locale, "钉钉有新提醒", "New DingTalk alert"),
            Self::Calendar => l_loc(locale, "日程即将开始", "Event starting soon"),
            Self::TencentMeeting => l_loc(locale, "腾讯会议提醒", "Tencent Meeting"),
            Self::Todo => l_loc(locale, "待办提醒", "Task reminder"),
            Self::Message => l_loc(locale, "新消息", "New message"),
            Self::Battery => l_loc(locale, "外设低电量", "Device battery low"),
            Self::Bluetooth => l_loc(locale, "蓝牙连接状态", "Bluetooth status"),
            Self::Volume => l_loc(locale, "系统音量", "System volume"),
            Self::CapsLock => l_loc(locale, "大写锁定", "Caps Lock"),
            Self::ImeSwitch => l_loc(locale, "输入法切换", "Input method"),
            Self::Microphone => l_loc(locale, "麦克风使用中", "Mic in use"),
            Self::Camera => l_loc(locale, "摄像头使用中", "Camera in use"),
            Self::Network => l_loc(locale, "网络连接状态", "Network status"),
            Self::Power => l_loc(locale, "电源与电量状态", "Power & battery"),
            Self::Usb => l_loc(locale, "外部存储设备", "External drive"),
            Self::Display => l_loc(locale, "外接显示器状态", "External display"),
            Self::Focus => l_loc(locale, "专注计时提醒", "Focus timer"),
            Self::Ai => l_loc(locale, "AI 任务与额度提醒", "AI tasks & quota"),
            Self::Weather => l_loc(locale, "天气关怀", "Weather alert"),
            Self::OffWork => l_loc(locale, "下班提醒", "Off-work alert"),
            Self::Water => l_loc(locale, "饮水提醒", "Water reminder"),
            Self::Sedentary => l_loc(locale, "久坐伸展提醒", "Stretch reminder"),
            Self::Mail => l_loc(locale, "邮箱新验证码", "New mail code"),
            Self::Care => l_loc(locale, "养宠护理提醒", "Pet care reminder"),
        }
    }
}

impl From<crate::assist::MessengerClient> for PawBagIcon {
    fn from(client: crate::assist::MessengerClient) -> Self {
        use crate::assist::MessengerClient::*;
        match client {
            WeChat => Self::WeChat,
            Qq => Self::Qq,
            WeCom => Self::WeCom,
            Feishu => Self::Feishu,
            DingTalk => Self::DingTalk,
        }
    }
}

impl From<crate::assist::calendar::MeetingProvider> for PawBagIcon {
    fn from(provider: crate::assist::calendar::MeetingProvider) -> Self {
        match provider {
            crate::assist::calendar::MeetingProvider::General => Self::Calendar,
            crate::assist::calendar::MeetingProvider::TencentMeeting => Self::TencentMeeting,
        }
    }
}

pub(super) enum BrandImage {
    Raster(&'static [u8]),
    Svg(&'static [u8]),
}

impl PawBagIcon {
    pub(super) fn brand_image(self) -> Option<(&'static str, BrandImage)> {
        Some(match self {
            Self::Qq => ("peeko-qq-client-icon", BrandImage::Raster(include_bytes!("../../../../../../resources/reminder-icons/qq.png"))),
            Self::WeChat => ("peeko-wechat-client-icon", BrandImage::Raster(include_bytes!("../../../../../../resources/reminder-icons/wechat.png"))),
            Self::WeCom => ("peeko-wecom-client-icon", BrandImage::Raster(include_bytes!("../../../../../../resources/reminder-icons/wecom.png"))),
            Self::DingTalk => ("peeko-dingtalk-client-icon", BrandImage::Raster(include_bytes!("../../../../../../resources/reminder-icons/dingtalk.png"))),
            Self::Feishu => ("peeko-feishu-client-icon", BrandImage::Svg(include_bytes!("../../../../../../resources/reminder-icons/feishu.svg"))),
            Self::TencentMeeting => ("peeko-tencent-meeting-client-icon", BrandImage::Raster(include_bytes!("../../../../../../resources/reminder-icons/tencent-meeting.png"))),
            _ => return None,
        })
    }
}

/// 返回各类消息/提醒事件的 `(主强调色, 浅底衬色)`，供百宝袋图标、灵动横幅与提醒卡片统一着色。
pub fn event_icon_colors(icon: PawBagIcon) -> (Color32, Color32) {
    match icon {
        PawBagIcon::WeChat => (
            Color32::from_rgb(7, 193, 96),
            Color32::from_rgb(234, 250, 241),
        ),
        PawBagIcon::Qq => (
            Color32::from_rgb(30, 136, 229),
            Color32::from_rgb(236, 245, 255),
        ),
        PawBagIcon::WeCom => (
            Color32::from_rgb(46, 124, 246),
            Color32::from_rgb(236, 243, 255),
        ),
        PawBagIcon::Feishu => (
            Color32::from_rgb(0, 184, 169),
            Color32::from_rgb(232, 250, 248),
        ),
        PawBagIcon::DingTalk => (
            Color32::from_rgb(0, 137, 255),
            Color32::from_rgb(234, 245, 255),
        ),
        PawBagIcon::Calendar => (
            Color32::from_rgb(224, 98, 76),
            Color32::from_rgb(254, 239, 236),
        ),
        PawBagIcon::Water => (
            Color32::from_rgb(45, 106, 145),
            Color32::from_rgb(226, 241, 247),
        ),
        PawBagIcon::Sedentary => (
            Color32::from_rgb(62, 111, 81),
            Color32::from_rgb(231, 241, 226),
        ),
        PawBagIcon::Mail => (
            Color32::from_rgb(217, 119, 6),
            Color32::from_rgb(254, 244, 230),
        ),
        PawBagIcon::Care => (
            Color32::from_rgb(232, 98, 92),
            Color32::from_rgb(255, 239, 238),
        ),
        PawBagIcon::TencentMeeting => (Color32::from_rgb(0, 108, 255), SAPPHIRE_LIGHT),
        PawBagIcon::Todo => (SAGE, SAGE_LIGHT),
        PawBagIcon::Message => (SAGE, SAGE_LIGHT),
        PawBagIcon::Battery => (CORAL_WARN, CORAL_LIGHT),
        PawBagIcon::Bluetooth | PawBagIcon::Volume => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::CapsLock => (CARAMEL, CARAMEL_LIGHT),
        PawBagIcon::ImeSwitch => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::Microphone => (Color32::from_rgb(245, 132, 16), CARAMEL_LIGHT),
        PawBagIcon::Camera => (SAGE, SAGE_LIGHT),
        PawBagIcon::Network => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::Power => (SAGE, SAGE_LIGHT),
        PawBagIcon::Usb => (CARAMEL, CARAMEL_LIGHT),
        PawBagIcon::Display => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::Focus => (Color32::from_rgb(138, 91, 181), Color32::from_rgb(246, 237, 255)),
        PawBagIcon::Ai => (Color32::from_rgb(112, 92, 240), Color32::from_rgb(240, 237, 255)),
        PawBagIcon::Weather => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::OffWork => (SAGE, SAGE_LIGHT),
        PawBagIcon::Paw => (CARAMEL, CARAMEL_LIGHT),
    }
}

/// 方向 1（灵动岛极简风）语义图标配色：返回 `(主色, 辅色/高光)`，随深浅皮肤自动适配明暗对比度。
fn semantic_glyph_palette(icon: PawBagIcon, is_dark: bool) -> (Color32, Color32) {
    match (icon, is_dark) {
        (PawBagIcon::Sedentary, true) => (
            Color32::from_rgb(0xF0, 0xC4, 0x6C),
            Color32::from_rgb(0xFB, 0xE2, 0xA8),
        ),
        (PawBagIcon::Sedentary, false) => (
            Color32::from_rgb(0xB8, 0x76, 0x14),
            Color32::from_rgb(0xD9, 0x98, 0x2E),
        ),
        (PawBagIcon::Water, true) => (
            Color32::from_rgb(56, 189, 248),
            Color32::from_rgb(224, 242, 254),
        ),
        (PawBagIcon::Water, false) => (
            Color32::from_rgb(2, 132, 199),
            Color32::from_rgb(255, 255, 255),
        ),
        (PawBagIcon::Focus, true) | (PawBagIcon::Ai, true) => (
            Color32::from_rgb(192, 132, 252),
            Color32::from_rgb(233, 213, 255),
        ),
        (PawBagIcon::Focus, false) | (PawBagIcon::Ai, false) => (
            Color32::from_rgb(126, 34, 206),
            Color32::from_rgb(192, 132, 252),
        ),
        (PawBagIcon::Calendar, true) => (
            Color32::from_rgb(251, 113, 133),
            Color32::from_rgb(255, 241, 242),
        ),
        (PawBagIcon::Calendar, false) => (
            Color32::from_rgb(225, 29, 72),
            Color32::from_rgb(255, 255, 255),
        ),
        (PawBagIcon::Mail, true) => (
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(24, 26, 32),
        ),
        (PawBagIcon::Mail, false) => (
            Color32::from_rgb(217, 119, 6),
            Color32::from_rgb(255, 251, 235),
        ),
        (PawBagIcon::Care, true) => (
            Color32::from_rgb(251, 146, 138),
            Color32::from_rgb(255, 228, 230),
        ),
        (PawBagIcon::Care, false) => (
            Color32::from_rgb(225, 72, 72),
            Color32::from_rgb(255, 228, 230),
        ),
        (PawBagIcon::Weather, true) => (
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(147, 197, 253),
        ),
        (PawBagIcon::Weather, false) => (
            Color32::from_rgb(234, 150, 12),
            Color32::from_rgb(37, 99, 235),
        ),
        (PawBagIcon::OffWork, true) => (
            Color32::from_rgb(52, 211, 153),
            Color32::from_rgb(20, 24, 30),
        ),
        (PawBagIcon::OffWork, false) => (
            Color32::from_rgb(5, 150, 105),
            Color32::from_rgb(255, 255, 255),
        ),
        (PawBagIcon::Todo, true) => (
            Color32::from_rgb(52, 211, 153),
            Color32::from_rgb(16, 46, 36),
        ),
        (PawBagIcon::Todo, false) => (
            Color32::from_rgb(16, 138, 92),
            Color32::from_rgb(236, 253, 245),
        ),
        (PawBagIcon::Battery, true) => (
            Color32::from_rgb(248, 113, 113),
            Color32::from_rgb(254, 202, 202),
        ),
        (PawBagIcon::Battery, false) => (
            Color32::from_rgb(220, 38, 38),
            Color32::from_rgb(252, 165, 165),
        ),
        (PawBagIcon::Bluetooth | PawBagIcon::Volume, true) => (
            Color32::from_rgb(96, 165, 250),
            Color32::from_rgb(191, 219, 254),
        ),
        (PawBagIcon::Bluetooth | PawBagIcon::Volume, false) => (
            Color32::from_rgb(37, 99, 235),
            Color32::from_rgb(147, 197, 253),
        ),
        (PawBagIcon::CapsLock, true) => (
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(253, 230, 138),
        ),
        (PawBagIcon::CapsLock, false) => (
            Color32::from_rgb(217, 119, 6),
            Color32::from_rgb(245, 158, 11),
        ),
        (PawBagIcon::ImeSwitch, true) => (
            Color32::from_rgb(96, 165, 250),
            Color32::from_rgb(191, 219, 254),
        ),
        (PawBagIcon::ImeSwitch, false) => (
            Color32::from_rgb(29, 101, 193),
            Color32::from_rgb(147, 197, 253),
        ),
        (PawBagIcon::Microphone, true) => (
            Color32::from_rgb(255, 159, 28),
            Color32::from_rgb(255, 214, 153),
        ),
        (PawBagIcon::Microphone, false) => (
            Color32::from_rgb(220, 104, 12),
            Color32::from_rgb(251, 146, 60),
        ),
        (PawBagIcon::Camera, true) => (
            Color32::from_rgb(74, 222, 128),
            Color32::from_rgb(187, 247, 208),
        ),
        (PawBagIcon::Camera, false) => (
            Color32::from_rgb(22, 163, 74),
            Color32::from_rgb(74, 222, 128),
        ),
        (PawBagIcon::Network, true) => (
            Color32::from_rgb(96, 165, 250),
            Color32::from_rgb(191, 219, 254),
        ),
        (PawBagIcon::Network, false) => (
            Color32::from_rgb(29, 101, 193),
            Color32::from_rgb(96, 165, 250),
        ),
        (PawBagIcon::Power, true) => (
            Color32::from_rgb(74, 222, 128),
            Color32::from_rgb(187, 247, 208),
        ),
        (PawBagIcon::Power, false) => (
            Color32::from_rgb(22, 148, 86),
            Color32::from_rgb(74, 222, 128),
        ),
        (PawBagIcon::Usb, true) => (
            Color32::from_rgb(245, 180, 96),
            Color32::from_rgb(253, 224, 171),
        ),
        (PawBagIcon::Usb, false) => (
            Color32::from_rgb(184, 106, 28),
            Color32::from_rgb(245, 180, 96),
        ),
        (PawBagIcon::Display, true) => (
            Color32::from_rgb(125, 211, 252),
            Color32::from_rgb(186, 230, 253),
        ),
        (PawBagIcon::Display, false) => (
            Color32::from_rgb(24, 114, 184),
            Color32::from_rgb(96, 165, 250),
        ),
        (PawBagIcon::Message, true) => (
            Color32::from_rgb(110, 231, 183),
            Color32::from_rgb(167, 243, 208),
        ),
        (PawBagIcon::Message, false) => (
            Color32::from_rgb(22, 134, 86),
            Color32::from_rgb(48, 168, 114),
        ),
        (_, true) => (
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(253, 230, 138),
        ),
        (_, false) => (
            Color32::from_rgb(194, 120, 52),
            Color32::from_rgb(245, 158, 11),
        ),
    }
}

/// 绘制与久坐页一致的侧面人体工学办公转椅（靠背、坐垫、扶手、气压杆、底座与双滚轮），支持任意旋转与深浅配色。
fn paint_ergonomic_chair_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    ink: Color32,
    _highlight: Color32,
    angle: f32,
) {
    let k = (radius / 15.2).max(0.15);
    let (sin, cos) = angle.sin_cos();
    let pt = |dx: f32, dy: f32| center + rot_v(Vec2::new(dx * k, dy * k), cos, sin);
    let bar = |a: (f32, f32), b: (f32, f32), w: f32| {
        let pa = pt(a.0, a.1);
        let pb = pt(b.0, b.1);
        let sw = (w * k).max(1.0);
        painter.line_segment([pa, pb], Stroke::new(sw, ink));
        painter.circle_filled(pa, sw * 0.5, ink);
        painter.circle_filled(pb, sw * 0.5, ink);
    };
    bar((-9.0, -13.0), (-7.0, 0.5), 5.0);
    bar((-7.0, 2.0), (8.5, 2.0), 4.6);
    bar((-4.0, -4.5), (5.0, -4.5), 2.2);
    bar((3.5, -4.5), (3.5, 0.0), 2.2);
    bar((0.5, 4.0), (0.5, 10.0), 2.6);
    bar((-9.0, 11.0), (10.0, 11.0), 2.4);
    for dx in [-9.0_f32, 10.0] {
        painter.circle_filled(pt(dx, 14.0), (2.0 * k).max(1.0), ink);
    }
}

/// 绘制通透流线水滴与弧形镜面高光。
fn paint_water_droplet_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    ink: Color32,
    highlight: Color32,
    angle: f32,
) {
    let (sin, cos) = angle.sin_cos();
    let point = |x: f32, y: f32| center + rot_v(Vec2::new(x, y) * radius, cos, sin);
    let tip = point(0.0, -0.80);
    let base = point(0.0, 0.78);
    let bezier = |a: Pos2, b: Pos2, c: Pos2, d: Pos2, t: f32| {
        let u = 1.0 - t;
        (a.to_vec2() * u.powi(3)
            + b.to_vec2() * (3.0 * u * u * t)
            + c.to_vec2() * (3.0 * u * t * t)
            + d.to_vec2() * t.powi(3))
        .to_pos2()
    };
    let mut outline = Vec::with_capacity(24);
    for n in 0..12 {
        outline.push(bezier(
            tip,
            point(0.18, -0.52),
            point(0.92, 0.56),
            base,
            n as f32 / 12.0,
        ));
    }
    for n in 0..12 {
        outline.push(bezier(
            base,
            point(-0.92, 0.56),
            point(-0.18, -0.52),
            tip,
            n as f32 / 12.0,
        ));
    }
    painter.add(egui::Shape::convex_polygon(outline, ink, Stroke::NONE));
    let glint = Stroke::new((radius * 0.12).max(0.85), highlight);
    painter.add(egui::Shape::line(
        vec![
            point(-0.26, 0.02),
            point(-0.34, 0.24),
            point(-0.22, 0.42),
        ],
        glint,
    ));
}

pub(super) fn paint_health_medallion(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    icon: PawBagIcon,
    alpha: f32,
    angle: f32,
) {
    let (ink, surface) = event_icon_colors(icon);
    let outline = ink;
    let ink = with_alpha_scaled(ink, alpha);
    let light = with_alpha_scaled(Color32::WHITE, 0.86 * alpha);

    painter.circle_filled(center, radius, with_alpha_scaled(surface, alpha));
    painter.circle_stroke(
        center,
        radius,
        Stroke::new((radius * 0.065).max(0.55), with_alpha_scaled(outline, alpha)),
    );
    if icon == PawBagIcon::Water {
        paint_water_droplet_glyph(painter, center, radius * 0.78, ink, light, angle);
    } else {
        paint_ergonomic_chair_glyph(painter, center, radius * 0.72, ink, light, angle);
    }
}

pub(super) fn paint_reminder_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    icon: PawBagIcon,
    ink: Color32,
    angle: f32,
) {
    let (sin, cos) = angle.sin_cos();
    let at = |x, y| center + rot_v(Vec2::new(x, y) * radius, cos, sin);
    let stroke = Stroke::new((radius * 0.14).max(0.8), ink);
    let line = |a, b| painter.line_segment([a, b], stroke);
    let box_shape = |x, y, w, h| {
        paint_rotated_box(painter, center, Vec2::new(x, y) * radius,
            Vec2::new(w, h) * radius, 0.08 * radius, cos, sin, ink);
    };
    match icon {
        PawBagIcon::Battery => {
            painter.add(egui::Shape::closed_line(
                vec![at(-0.58, -0.30), at(0.39, -0.30), at(0.39, 0.30), at(-0.58, 0.30)],
                stroke,
            ));
            box_shape(0.55, 0.0, 0.18, 0.25);
            box_shape(-0.34, 0.0, 0.20, 0.30);
        }
        PawBagIcon::Bluetooth => {
            painter.add(egui::Shape::line(vec![
                at(-0.35, -0.34), at(0.36, 0.31), at(0.02, 0.66), at(0.02, -0.66),
                at(0.36, -0.31), at(-0.35, 0.34),
            ], stroke));
        }
        PawBagIcon::Volume => {
            box_shape(-0.48, 0.0, 0.33, 0.42);
            painter.add(egui::Shape::convex_polygon(vec![
                at(-0.35, -0.21), at(0.02, -0.5), at(0.02, 0.5), at(-0.35, 0.21),
            ], ink, Stroke::NONE));
            painter.add(egui::Shape::line(vec![at(0.2, -0.26), at(0.30, 0.0), at(0.2, 0.26)], stroke));
            painter.add(egui::Shape::line(vec![at(0.36, -0.44), at(0.54, 0.0), at(0.36, 0.44)], stroke));
        }
        PawBagIcon::CapsLock => {
            painter.add(egui::Shape::line(vec![at(-0.49, -0.02), at(0.0, -0.52), at(0.49, -0.02)], stroke));
            line(at(0.0, -0.42), at(0.0, 0.25));
            line(at(-0.38, 0.46), at(0.38, 0.46));
        }
        PawBagIcon::ImeSwitch => {
            // 极简中/英输入法方框徽标（圆角方框 + 中轴与横梁）
            let frame = Rect::from_center_size(center, Vec2::splat(radius * 1.16));
            painter.rect_stroke(frame, radius * 0.24, stroke, StrokeKind::Inside);
            line(at(-0.32, -0.14), at(0.32, -0.14));
            line(at(-0.32, 0.14), at(0.32, 0.14));
            line(at(-0.32, -0.14), at(-0.32, 0.14));
            line(at(0.32, -0.14), at(0.32, 0.14));
            line(at(0.0, -0.38), at(0.0, 0.38));
        }
        PawBagIcon::Microphone => {
            // 胶囊麦头 + U 形托架 + 底座
            let head = Rect::from_center_size(at(0.0, -0.22), Vec2::new(radius * 0.48, radius * 0.72));
            painter.rect_filled(head, radius * 0.24, ink);
            let mut arc = Vec::with_capacity(9);
            for i in 0..=8 {
                let a = std::f32::consts::PI * (i as f32 / 8.0);
                arc.push(at(0.44 * a.cos(), -0.06 + 0.40 * a.sin()));
            }
            painter.add(egui::Shape::line(arc, stroke));
            line(at(0.0, 0.34), at(0.0, 0.56));
            line(at(-0.28, 0.56), at(0.28, 0.56));
        }
        PawBagIcon::Camera => {
            // 圆润机身 + 右侧取景楔形镜头
            let body = Rect::from_center_size(at(-0.16, 0.0), Vec2::new(radius * 0.86, radius * 0.68));
            painter.rect_filled(body, radius * 0.18, ink);
            painter.add(egui::Shape::convex_polygon(
                vec![at(0.26, -0.10), at(0.62, -0.30), at(0.62, 0.30), at(0.26, 0.10)],
                ink,
                Stroke::NONE,
            ));
        }
        PawBagIcon::Network => {
            // 极简三阶 Wi-Fi 信号弧 + 底部圆点
            for r_frac in [0.58_f32, 0.36] {
                let mut arc = Vec::with_capacity(9);
                for i in 0..=8 {
                    let a = -std::f32::consts::FRAC_PI_4 * 3.0
                        + (std::f32::consts::FRAC_PI_2) * (i as f32 / 8.0);
                    arc.push(at(r_frac * a.cos(), 0.28 + r_frac * a.sin()));
                }
                painter.add(egui::Shape::line(arc, stroke));
            }
            painter.circle_filled(at(0.0, 0.34), (radius * 0.13).max(1.2), ink);
        }
        PawBagIcon::Power => {
            // 极简实心闪电符号
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at(0.10, -0.58),
                    at(-0.36, 0.06),
                    at(0.02, 0.06),
                    at(-0.10, 0.58),
                    at(0.36, -0.06),
                    at(-0.02, -0.06),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        PawBagIcon::Usb => {
            // 极简 U 盘/移动存储图标
            let body = Rect::from_center_size(at(0.0, 0.14), Vec2::new(radius * 0.72, radius * 0.78));
            painter.rect_stroke(body, radius * 0.16, stroke, StrokeKind::Inside);
            let plug = Rect::from_center_size(at(0.0, -0.38), Vec2::new(radius * 0.42, radius * 0.28));
            painter.rect_stroke(plug, radius * 0.06, stroke, StrokeKind::Inside);
            line(at(-0.09, -0.38), at(-0.09, -0.34));
            line(at(0.09, -0.38), at(0.09, -0.34));
        }
        PawBagIcon::Display => {
            // 极简显示器框 + 底座
            let screen = Rect::from_center_size(at(0.0, -0.10), Vec2::new(radius * 1.06, radius * 0.72));
            painter.rect_stroke(screen, radius * 0.14, stroke, StrokeKind::Inside);
            line(at(0.0, 0.26), at(0.0, 0.46));
            line(at(-0.28, 0.46), at(0.28, 0.46));
        }
        PawBagIcon::Focus => {
            painter.circle_stroke(at(0.0, 0.06), radius * 0.46, stroke);
            line(at(0.0, 0.05), at(0.0, -0.24));
            line(at(0.0, 0.05), at(0.24, 0.16));
            line(at(-0.14, -0.57), at(0.14, -0.57));
        }
        PawBagIcon::Ai => {
            // 精致四芒星 AI 符号 + 右上星点
            let pts = vec![
                at(0.0, -0.56),
                at(0.15, -0.15),
                at(0.56, 0.0),
                at(0.15, 0.15),
                at(0.0, 0.56),
                at(-0.15, 0.15),
                at(-0.56, 0.0),
                at(-0.15, -0.15),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            painter.circle_filled(at(0.0, 0.0), (radius * 0.14).max(1.0), ink);
            painter.circle_filled(at(0.42, -0.42), (radius * 0.11).max(0.9), ink);
        }
        PawBagIcon::Weather => {
            painter.circle_stroke(at(0.25, -0.27), radius * 0.29, stroke);
            painter.circle_filled(at(-0.32, 0.08), radius * 0.24, ink);
            painter.circle_filled(at(-0.05, -0.06), radius * 0.32, ink);
            painter.circle_filled(at(0.30, 0.10), radius * 0.23, ink);
            box_shape(0.0, 0.23, 0.98, 0.23);
        }
        PawBagIcon::OffWork => {
            line(at(-0.59, -0.05), at(0.0, -0.55));
            line(at(0.0, -0.55), at(0.59, -0.05));
            box_shape(0.0, 0.21, 0.77, 0.47);
        }
        PawBagIcon::Todo => {
            painter.add(egui::Shape::closed_line(
                vec![
                    at(-0.46, -0.46),
                    at(0.46, -0.46),
                    at(0.46, 0.46),
                    at(-0.46, 0.46),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![at(-0.26, 0.02), at(-0.05, 0.24), at(0.28, -0.20)],
                Stroke::new((radius * 0.16).max(0.95), ink),
            ));
        }
        PawBagIcon::Message => {
            box_shape(0.0, -0.07, 1.07, 0.68);
            painter.add(egui::Shape::convex_polygon(
                vec![at(-0.29, 0.20), at(-0.29, 0.49), at(0.03, 0.20)],
                ink, Stroke::NONE,
            ));
        }
        _ => {}
    }
}

/// 独立绘制高辨识度语义事件/IM 图标（方向 1：灵动岛极简无圆底彩色矢量 + 高清圆角 App 图标）：
/// 支持右上角 `2.6px` 纯净红点（带背景裁切感，绝不堆砌未读数字）。
pub fn paint_semantic_event_badge(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    icon: PawBagIcon,
    alpha: f32,
    show_unread_dot: bool,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 || radius <= 1.0 {
        return;
    }
    let s = (radius / 9.4).max(0.35);
    let skin = active_desktop_skin(painter.ctx());
    let (raw_primary, raw_secondary) = semantic_glyph_palette(icon, skin.is_dark);
    let primary = with_alpha_scaled(raw_primary, alpha);
    let secondary = with_alpha_scaled(raw_secondary, alpha);

    match icon {
        PawBagIcon::WeChat
        | PawBagIcon::Qq
        | PawBagIcon::WeCom
        | PawBagIcon::Feishu
        | PawBagIcon::DingTalk
        | PawBagIcon::TencentMeeting => {
            // 补偿顶栏 compact_notice_radius 对 QQ/微信的收紧以及白底卡片的视觉收缩，使全系图标观感与喝水图标齐平
            let brand_scale = match icon {
                PawBagIcon::Qq => 1.08,
                PawBagIcon::WeChat => 1.04,
                PawBagIcon::WeCom | PawBagIcon::Feishu => 1.02,
                _ => 1.0,
            };
            paint_brand_icon(painter, center, radius * brand_scale, icon, alpha, 0.0);
        }
        PawBagIcon::Water => {
            paint_water_droplet_glyph(painter, center, radius * 0.98, primary, secondary, 0.0);
        }
        PawBagIcon::Sedentary => {
            paint_ergonomic_chair_glyph(painter, center, radius * 0.90, primary, secondary, 0.0);
        }
        PawBagIcon::Calendar => {
            let body_r = Rect::from_center_size(
                center + Vec2::new(0.0, 1.1 * s),
                Vec2::new(15.0 * s, 13.4 * s),
            );
            painter.rect_filled(body_r, 2.7 * s, secondary);
            painter.rect_stroke(
                body_r,
                2.7 * s,
                Stroke::new((1.25 * s).max(0.9), primary),
                StrokeKind::Inside,
            );
            let head_r = Rect::from_min_max(
                body_r.min,
                Pos2::new(body_r.right(), body_r.top() + 4.5 * s),
            );
            painter.rect_filled(head_r, 2.4 * s, primary);
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(head_r.left(), head_r.top() + 2.2 * s),
                    head_r.max,
                ),
                0.0,
                primary,
            );
            for dx in [-3.5_f32, 3.5_f32] {
                painter.line_segment(
                    [
                        center + Vec2::new(dx * s, -7.5 * s),
                        center + Vec2::new(dx * s, -4.2 * s),
                    ],
                    Stroke::new((1.75 * s).max(1.15), primary),
                );
            }
            painter.circle_filled(
                center + Vec2::new(0.0, 3.1 * s),
                (2.05 * s).max(1.2),
                primary,
            );
        }
        PawBagIcon::Todo => {
            let box_r = Rect::from_center_size(center, Vec2::splat(13.6 * s));
            let sw = (1.65 * s).max(1.1_f32);
            painter.rect_filled(
                box_r,
                3.1 * s,
                with_alpha_scaled(raw_primary, if skin.is_dark { 0.20 } else { 0.14 } * alpha),
            );
            painter.rect_stroke(box_r, 3.1 * s, Stroke::new(sw, primary), StrokeKind::Inside);
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-3.4 * s, 0.3 * s),
                    center + Vec2::new(-0.7 * s, 3.0 * s),
                    center + Vec2::new(3.8 * s, -2.5 * s),
                ],
                Stroke::new((1.85 * s).max(1.2_f32), primary),
            ));
        }
        PawBagIcon::Mail => {
            let env = Rect::from_center_size(center, Vec2::new(16.2 * s, 11.8 * s));
            painter.rect_filled(env, 2.4 * s, primary);
            let fold_ink = if skin.is_dark {
                with_alpha_scaled(skin.surface, alpha)
            } else {
                secondary
            };
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-6.4 * s, -3.9 * s),
                    center + Vec2::new(0.0, 1.4 * s),
                    center + Vec2::new(6.4 * s, -3.9 * s),
                ],
                Stroke::new((1.55 * s).max(1.05), fold_ink),
            ));
        }
        PawBagIcon::Care => {
            paint_paw_icon(painter, center + Vec2::new(0.0, 0.5 * s), 1.32 * s, primary);
        }
        PawBagIcon::Weather => {
            // 暖阳 + 天蓝云朵双色图标（放大至与饮水图标等重）
            painter.circle_filled(
                center + Vec2::new(3.5 * s, -3.4 * s),
                (3.8 * s).max(2.0),
                primary,
            );
            painter.circle_filled(
                center + Vec2::new(-3.7 * s, 2.5 * s),
                (3.7 * s).max(1.9),
                secondary,
            );
            painter.circle_filled(
                center + Vec2::new(0.3 * s, 0.2 * s),
                (4.5 * s).max(2.2),
                secondary,
            );
            painter.circle_filled(
                center + Vec2::new(4.4 * s, 2.6 * s),
                (3.4 * s).max(1.8),
                secondary,
            );
            painter.rect_filled(
                Rect::from_min_max(
                    center + Vec2::new(-3.8 * s, 1.8 * s),
                    center + Vec2::new(4.4 * s, 6.2 * s),
                ),
                0.0,
                secondary,
            );
        }
        PawBagIcon::OffWork => {
            let roof = vec![
                center + Vec2::new(-8.0 * s, 0.1 * s),
                center + Vec2::new(0.0, -7.2 * s),
                center + Vec2::new(8.0 * s, 0.1 * s),
            ];
            painter.add(egui::Shape::convex_polygon(roof, primary, Stroke::NONE));
            painter.rect_filled(
                Rect::from_min_max(
                    center + Vec2::new(-5.6 * s, -0.7 * s),
                    center + Vec2::new(5.6 * s, 7.0 * s),
                ),
                1.6 * s,
                primary,
            );
            let door_ink = if skin.is_dark {
                with_alpha_scaled(skin.surface, alpha)
            } else {
                secondary
            };
            painter.rect_filled(
                Rect::from_min_max(
                    center + Vec2::new(-1.8 * s, 1.8 * s),
                    center + Vec2::new(1.8 * s, 7.2 * s),
                ),
                1.1 * s,
                door_ink,
            );
        }
        PawBagIcon::Focus => {
            let sw = Stroke::new((1.7 * s).max(1.15), primary);
            let dial_c = center + Vec2::new(0.0, 1.2 * s);
            let dial_r = (6.6 * s).max(3.4);
            painter.circle_filled(dial_c, dial_r - 0.8 * s, with_alpha_scaled(raw_primary, 0.18 * alpha));
            painter.circle_stroke(dial_c, dial_r, sw);
            painter.line_segment(
                [center + Vec2::new(-2.6 * s, -7.4 * s), center + Vec2::new(2.6 * s, -7.4 * s)],
                sw,
            );
            painter.line_segment(
                [center + Vec2::new(0.0, -7.2 * s), center + Vec2::new(0.0, -5.3 * s)],
                sw,
            );
            painter.line_segment([dial_c, dial_c + Vec2::new(0.0, -3.8 * s)], sw);
            painter.line_segment([dial_c, dial_c + Vec2::new(3.1 * s, 1.7 * s)], sw);
            painter.circle_filled(dial_c, (1.05 * s).max(0.8), primary);
        }
        PawBagIcon::Ai => {
            let sw = Stroke::new((1.65 * s).max(1.1), primary);
            let r = (7.2 * s).max(3.8);
            let inner = r * 0.30;
            let star = vec![
                center + Vec2::new(0.0, -r),
                center + Vec2::new(inner, -inner),
                center + Vec2::new(r, 0.0),
                center + Vec2::new(inner, inner),
                center + Vec2::new(0.0, r),
                center + Vec2::new(-inner, inner),
                center + Vec2::new(-r, 0.0),
                center + Vec2::new(-inner, -inner),
            ];
            painter.add(egui::Shape::closed_line(star, sw));
            painter.circle_filled(center, (1.8 * s).max(1.1), with_alpha_scaled(raw_primary, 0.32 * alpha));
            painter.circle_filled(center + Vec2::new(5.2 * s, -5.2 * s), (1.35 * s).max(0.9), primary);
        }
        PawBagIcon::Bluetooth => {
            paint_reminder_glyph(painter, center, radius * 1.24, icon, primary, 0.0);
        }
        PawBagIcon::Microphone => {
            paint_reminder_glyph(painter, center, radius * 1.32, icon, primary, 0.0);
        }
        PawBagIcon::Battery
        | PawBagIcon::Volume
        | PawBagIcon::CapsLock
        | PawBagIcon::ImeSwitch
        | PawBagIcon::Camera
        | PawBagIcon::Network
        | PawBagIcon::Power
        | PawBagIcon::Usb
        | PawBagIcon::Display
        | PawBagIcon::Message => {
            paint_reminder_glyph(painter, center, radius * 1.36, icon, primary, 0.0);
        }
        PawBagIcon::Paw => {
            paint_paw_icon(painter, center + Vec2::new(0.0, 0.3 * s), 1.28 * s, primary);
        }
    }

    if show_unread_dot {
        let dot_off = match icon {
            PawBagIcon::Qq => 0.78,
            PawBagIcon::WeChat | PawBagIcon::WeCom | PawBagIcon::Feishu => 0.76,
            _ => 0.74,
        };
        let dot_c = center + Vec2::new(radius * dot_off, -radius * dot_off);
        paint_notice_dot(painter, dot_c, s, alpha);
    }
}

pub(super) fn paint_notice_dot(painter: &egui::Painter, center: Pos2, scale: f32, alpha: f32) {
    let skin = active_desktop_skin(painter.ctx());
    let base = skin.surface;
    let cutout = Color32::from_rgb(base.r(), base.g(), base.b());
    let dot_r = (2.45 * scale).clamp(1.85, 3.2);
    let halo_r = dot_r + (1.05 * scale).clamp(0.85, 1.35);
    painter.circle_filled(center, halo_r, with_alpha_scaled(cutout, alpha));
    painter.circle_filled(
        center,
        dot_r,
        with_alpha_scaled(Color32::from_rgb(255, 59, 48), alpha),
    );
}

/// 新提醒到达前 2.2 秒产生阻尼钟摆摇晃，随后完全静止零重绘。
#[inline]
pub fn damped_bell_swing(elapsed_secs: f32) -> f32 {
    if !(0.0..2.2).contains(&elapsed_secs) {
        0.0
    } else {
        (-elapsed_secs * 2.5).exp() * (elapsed_secs * 15.0).sin() * 0.42
    }
}

/// 绘制支持阻尼钟摆摇晃的精致矢量小铃铛 + 可选右上角红点（零文字节点）。
pub fn paint_swinging_bell(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    swing_rad: f32,
    show_dot: bool,
) {
    let pivot = Pos2::new(center.x, center.y - size * 0.42);
    let (ca, sa) = (swing_rad.cos(), swing_rad.sin());
    let rot = |dx: f32, dy: f32| -> Pos2 {
        Pos2::new(pivot.x + dx * ca - dy * sa, pivot.y + dx * sa + dy * ca)
    };
    let sw = (size * 0.125).max(1.15);
    let st = Stroke::new(sw, color);
    // 顶部挂环
    painter.circle_filled(pivot, (size * 0.08).max(0.8), color);
    // 铃身弧顶与侧壁
    let dome_pts = vec![
        rot(-size * 0.30, size * 0.68),
        rot(-size * 0.24, size * 0.26),
        rot(-size * 0.14, size * 0.10),
        rot(0.0, size * 0.05),
        rot(size * 0.14, size * 0.10),
        rot(size * 0.24, size * 0.26),
        rot(size * 0.30, size * 0.68),
    ];
    painter.add(egui::Shape::line(dome_pts, st));
    painter.line_segment(
        [rot(-size * 0.36, size * 0.68), rot(size * 0.36, size * 0.68)],
        st,
    );
    // 铃舌
    painter.circle_filled(
        rot(swing_rad * size * 0.12, size * 0.83),
        (size * 0.10).max(1.0),
        color,
    );
    if show_dot {
        let skin = active_desktop_skin(painter.ctx());
        let cutout = if skin.is_dark {
            skin.surface
        } else {
            skin.surface_elevated
        };
        let dot_c = center + Vec2::new(size * 0.34, -size * 0.32);
        painter.circle_filled(dot_c, (size * 0.22).max(2.2), cutout);
        painter.circle_filled(
            dot_c,
            (size * 0.15).max(1.6),
            Color32::from_rgb(255, 59, 48),
        );
    }
}
