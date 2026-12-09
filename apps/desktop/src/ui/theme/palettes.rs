//! 设置窗口双色主题、桌面全域氛围皮肤（含 WCAG 对比度保底与主题包派生）与色彩数学工具。

use super::icons::{event_icon_colors, PawBagIcon};
use super::{
    BORDER_SOFT, CARAMEL, CARAMEL_LIGHT, COCOA_TEXT, CREAM_CARD, OATMEAL_BG, WARM_HOVER,
    WARM_SURFACE,
};
use crate::config::{DesktopSkinPreset, PawColor, PawPreset, SettingsTheme};
use eframe::egui::{self, Color32, CornerRadius, Stroke, Vec2, Visuals};

// ==================== 设置窗口专属双色主题（不污染透明桌面猫舞台） ====================

pub fn system_prefers_dark(ctx: &egui::Context) -> bool {
    let id = egui::Id::new("peeko-sys-dark-probe");
    if let Some((at, dark)) = ctx.data(|d| d.get_temp::<(std::time::Instant, bool)>(id)) {
        if at.elapsed() < std::time::Duration::from_secs(1) {
            return dark;
        }
    }
    #[cfg(windows)]
    let dark = {
        use windows::core::w;
        use windows::Win32::System::Registry::{
            RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
        };
        let mut val = 1u32;
        let mut sz = 4u32;
        unsafe {
            let _ = RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut val as *mut u32).cast()),
                Some(&mut sz),
            );
        }
        val == 0
    };
    #[cfg(not(windows))]
    let dark = ctx.input(|i| i.raw.system_theme) == Some(egui::Theme::Dark);
    ctx.data_mut(|d| d.insert_temp(id, (std::time::Instant::now(), dark)));
    dark
}

#[derive(Clone, Copy, Debug)]
pub struct SettingsPalette {
    pub dark: bool,
    pub canvas_bg: Color32,
    pub sidebar_bg: Color32,
    pub card_bg: Color32,
    pub subtle_bg: Color32,
    pub input_bg: Color32,
    pub control_bg: Color32,
    pub control_hover: Color32,
    pub nav_hover: Color32,
    pub nav_active: Color32,
    pub selected_pill: Color32,
    pub selected_pill_border: Color32,
    pub selected_pill_shadow: Color32,
    pub border: Color32,
    pub divider: Color32,
    pub row_divider: Color32,
    pub input_border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub caramel: Color32,
    pub accent_fill: Color32,
    pub caramel_soft: Color32,
    pub sapphire: Color32,
    pub sapphire_soft: Color32,
    pub sage: Color32,
    pub sage_soft: Color32,
    pub coral: Color32,
    pub coral_soft: Color32,
    pub switch_off: Color32,
}

impl SettingsPalette {
    /// 暖瓷松绿浅色主题（Warm Porcelain + Pine Green），清透暖瓷画布配沉静松柏绿强调色。
    pub const fn cream_light() -> Self {
        Self {
            dark: false,
            canvas_bg: Color32::from_rgb(246, 245, 240),
            sidebar_bg: Color32::from_rgb(239, 239, 232),
            card_bg: Color32::from_rgb(255, 255, 252),
            subtle_bg: Color32::from_rgb(242, 241, 235),
            input_bg: Color32::from_rgb(255, 255, 255),
            control_bg: Color32::from_rgb(240, 239, 233),
            control_hover: Color32::from_rgb(231, 232, 224),
            nav_hover: Color32::from_rgb(232, 236, 230),
            nav_active: Color32::from_rgb(255, 255, 252),
            selected_pill: Color32::from_rgb(228, 239, 233),
            selected_pill_border: Color32::from_rgb(176, 208, 191),
            selected_pill_shadow: Color32::from_rgba_premultiplied(20, 42, 32, 16),
            border: Color32::from_rgb(227, 226, 218),
            divider: Color32::from_rgb(230, 229, 221),
            row_divider: Color32::from_rgb(237, 236, 230),
            input_border: Color32::from_rgb(196, 200, 193),
            text: Color32::from_rgb(30, 37, 32),
            muted: Color32::from_rgb(87, 99, 91),
            caramel: Color32::from_rgb(42, 117, 82),
            accent_fill: Color32::from_rgb(46, 125, 88),
            caramel_soft: Color32::from_rgb(220, 238, 228),
            sapphire: Color32::from_rgb(34, 102, 196),
            sapphire_soft: Color32::from_rgb(232, 242, 252),
            sage: Color32::from_rgb(38, 120, 82),
            sage_soft: Color32::from_rgb(226, 242, 233),
            coral: Color32::from_rgb(212, 52, 52),
            coral_soft: Color32::from_rgb(253, 238, 238),
            switch_off: Color32::from_rgb(166, 173, 168),
        }
    }

    /// 曜石岩灰深色主题（Obsidian Slate + Soft Pine Green），保持 侧栏 < 画布 < 卡片 < 选中胶囊 递增层级。
    pub const fn mocha_dark() -> Self {
        Self {
            dark: true,
            canvas_bg: Color32::from_rgb(24, 28, 27),
            sidebar_bg: Color32::from_rgb(19, 23, 22),
            card_bg: Color32::from_rgb(32, 37, 36),
            subtle_bg: Color32::from_rgb(38, 44, 42),
            input_bg: Color32::from_rgb(26, 31, 30),
            control_bg: Color32::from_rgb(28, 33, 32),
            control_hover: Color32::from_rgb(45, 53, 50),
            nav_hover: Color32::from_rgb(36, 43, 40),
            nav_active: Color32::from_rgb(46, 56, 52),
            selected_pill: Color32::from_rgb(44, 54, 49),
            selected_pill_border: Color32::from_rgb(68, 94, 81),
            selected_pill_shadow: Color32::from_black_alpha(84),
            border: Color32::from_rgb(54, 62, 59),
            divider: Color32::from_rgb(49, 57, 54),
            row_divider: Color32::from_rgb(46, 53, 50),
            input_border: Color32::from_rgb(82, 94, 89),
            text: Color32::from_rgb(240, 245, 242),
            muted: Color32::from_rgb(176, 189, 182),
            caramel: Color32::from_rgb(110, 212, 162),
            accent_fill: Color32::from_rgb(43, 122, 85),
            caramel_soft: Color32::from_rgb(30, 56, 44),
            sapphire: Color32::from_rgb(96, 165, 250),
            sapphire_soft: Color32::from_rgb(28, 46, 68),
            sage: Color32::from_rgb(102, 216, 158),
            sage_soft: Color32::from_rgb(27, 53, 41),
            coral: Color32::from_rgb(248, 113, 113),
            coral_soft: Color32::from_rgb(61, 34, 38),
            switch_off: Color32::from_rgb(96, 108, 103),
        }
    }

    pub fn resolve(theme: SettingsTheme, ctx: &egui::Context) -> Self {
        if theme.is_dark(system_prefers_dark(ctx)) {
            Self::mocha_dark()
        } else {
            Self::cream_light()
        }
    }
}

/// 生成仅作用于设置窗口内部 Scope 的 `egui::Style`，绝不污染根视口透明舞台。
pub fn settings_scoped_style(base: &egui::Style, pal: &SettingsPalette) -> egui::Style {
    let mut style = base.clone();
    let mut v = if pal.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.override_text_color = Some(pal.text);
    v.panel_fill = pal.canvas_bg;
    v.window_fill = pal.card_bg;
    v.faint_bg_color = pal.subtle_bg;
    v.extreme_bg_color = pal.input_bg;
    v.window_corner_radius = CornerRadius::same(12);
    v.window_stroke = Stroke::new(1.0_f32, pal.border);

    v.widgets.noninteractive.bg_fill = pal.card_bg;
    v.widgets.noninteractive.weak_bg_fill = pal.subtle_bg;
    v.widgets.noninteractive.bg_stroke = Stroke::new(0.85_f32, pal.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    v.widgets.inactive.bg_fill = pal.input_bg;
    v.widgets.inactive.weak_bg_fill = pal.subtle_bg;
    v.widgets.inactive.bg_stroke = Stroke::new(0.95_f32, pal.input_border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    v.widgets.inactive.corner_radius = CornerRadius::same(8);

    v.widgets.hovered.bg_fill = pal.control_hover;
    v.widgets.hovered.weak_bg_fill = pal.control_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.1_f32, pal.caramel.gamma_multiply(0.8));
    v.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, pal.text);
    v.widgets.hovered.corner_radius = CornerRadius::same(8);

    v.widgets.active.bg_fill = pal.caramel_soft;
    v.widgets.active.weak_bg_fill = pal.caramel_soft;
    v.widgets.active.bg_stroke = Stroke::new(1.25_f32, pal.caramel);
    v.widgets.active.fg_stroke = Stroke::new(1.35_f32, pal.text);
    v.widgets.active.corner_radius = CornerRadius::same(8);

    v.widgets.open.bg_fill = pal.control_hover;
    v.widgets.open.weak_bg_fill = pal.control_hover;
    v.widgets.open.bg_stroke = Stroke::new(1.15_f32, pal.caramel);
    v.widgets.open.fg_stroke = Stroke::new(1.2_f32, pal.text);
    v.widgets.open.corner_radius = CornerRadius::same(8);

    v.selection.bg_fill = pal.caramel_soft;
    v.selection.stroke = Stroke::new(1.2_f32, pal.caramel);

    style.visuals = v;
    use super::typography::{sfont, tfont, Surface, TypeRole};
    use egui::TextStyle;
    style.text_styles.insert(TextStyle::Small, sfont(TypeRole::Footnote));
    style.text_styles.insert(TextStyle::Body, sfont(TypeRole::Body));
    style.text_styles.insert(TextStyle::Button, tfont(Surface::Panel, TypeRole::Headline, 1.0));
    style.text_styles.insert(TextStyle::Monospace, sfont(TypeRole::Code));
    style.text_styles.insert(TextStyle::Heading, sfont(TypeRole::Title1));
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.bar_inner_margin = 2.0;
    style.spacing.scroll.bar_outer_margin = 2.0;
    style
}

/// 应用进宝奶油风 `egui::Visuals`（供透明桌面舞台与弹出抽屉使用）。
pub fn cream_visuals() -> Visuals {
    let mut v = Visuals::light();
    v.override_text_color = Some(COCOA_TEXT);
    v.panel_fill = OATMEAL_BG;
    v.window_fill = CREAM_CARD;
    v.faint_bg_color = WARM_SURFACE;
    v.extreme_bg_color = Color32::from_rgb(255, 255, 252);
    v.window_corner_radius = CornerRadius::same(14);
    v.window_stroke = Stroke::new(1.0_f32, BORDER_SOFT);

    v.widgets.noninteractive.bg_fill = CREAM_CARD;
    v.widgets.noninteractive.weak_bg_fill = WARM_SURFACE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SOFT);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, COCOA_TEXT);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    v.widgets.inactive.bg_fill = WARM_SURFACE;
    v.widgets.inactive.weak_bg_fill = WARM_SURFACE;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SOFT);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, COCOA_TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(8);

    v.widgets.hovered.bg_fill = WARM_HOVER;
    v.widgets.hovered.weak_bg_fill = WARM_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, CARAMEL);
    v.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, COCOA_TEXT);
    v.widgets.hovered.corner_radius = CornerRadius::same(8);

    v.widgets.active.bg_fill = CARAMEL_LIGHT;
    v.widgets.active.weak_bg_fill = CARAMEL_LIGHT;
    v.widgets.active.bg_stroke = Stroke::new(1.4_f32, CARAMEL);
    v.widgets.active.fg_stroke = Stroke::new(1.4_f32, COCOA_TEXT);
    v.widgets.active.corner_radius = CornerRadius::same(8);

    v.selection.bg_fill = CARAMEL_LIGHT;
    v.selection.stroke = Stroke::new(1.2_f32, CARAMEL);
    v
}

// ==================== 猫爪软垫布艺色彩体系与手绘纹理 ====================

/// 5 款预设布艺软垫标准色（与 `config::PawPreset` 保持一致）。
pub const PAW_PRESET_COLORS: [(PawPreset, Color32); 5] = [
    (PawPreset::SageGreen, Color32::from_rgb(146, 174, 142)),
    (PawPreset::CreamWhite, Color32::from_rgb(247, 241, 230)),
    (PawPreset::WarmApricot, Color32::from_rgb(236, 187, 140)),
    (PawPreset::HazeBlue, Color32::from_rgb(146, 169, 191)),
    (PawPreset::BeanPastePink, Color32::from_rgb(214, 152, 158)),
];

#[inline]
pub fn paw_color_to_color32(c: PawColor) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

#[inline]
pub fn color32_to_paw_color(c: Color32) -> PawColor {
    PawColor::new(c.r(), c.g(), c.b())
}

/// 校验并返回合法自定义颜色（支持 `#RRGGBB` 或 `RRGGBB`），无效输入返回 `Err`。
pub fn validate_custom_paw_hex(input: &str) -> Result<PawColor, &'static str> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("请输入 #RRGGBB 十六进制颜色值");
    }
    PawColor::from_hex(trimmed).ok_or("颜色格式需为 #RRGGBB（例如 #8BA888）")
}

#[inline]
pub(crate) fn mix_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgb(
        (a.r() as f32 * inv + b.r() as f32 * t).round().clamp(0.0, 255.0) as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round().clamp(0.0, 255.0) as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round().clamp(0.0, 255.0) as u8,
    )
}

/// 严格按线性通道预乘构造半透明色（适用于不透明 RGB + 目标不透明度 `0..=1`，
/// 严格保证 `r/g/b <= a`，避免 `from_rgba_unmultiplied` 的 sRGB 伽马预乘在深色/磨砂底面产生加法发白）。
#[inline]
pub(crate) fn linear_premul(c: Color32, alpha: f32) -> Color32 {
    let f = alpha.clamp(0.0, 1.0);
    let a = (255.0 * f).round().clamp(0.0, 255.0) as u8;
    if a == 0 {
        return Color32::TRANSPARENT;
    }
    let [r, g, b] = if c.a() == 255 {
        [c.r(), c.g(), c.b()]
    } else if c.a() == 0 {
        return Color32::TRANSPARENT;
    } else {
        let [ur, ug, ub, _] = c.to_srgba_unmultiplied();
        [ur, ug, ub]
    };
    let scale = a as f32 / 255.0;
    let ch = |v: u8| (v as f32 * scale).round().clamp(0.0, a as f32) as u8;
    Color32::from_rgba_premultiplied(ch(r), ch(g), ch(b), a)
}

/// 按比例线性缩放已预乘 `Color32` 的全部通道（`r/g/b/a` 同步缩放并钳制 `r/g/b <= a`），
/// 避免对已预乘色再次调用 `from_rgba_unmultiplied` 造成二次预乘与暗底过曝。
#[inline]
pub(crate) fn linear_scale_alpha(c: Color32, scale: f32) -> Color32 {
    let s = scale.clamp(0.0, 1.0);
    let base_a = c.a();
    if base_a == 0 || s <= 0.0 {
        return Color32::TRANSPARENT;
    }
    let a = (base_a as f32 * s).round().clamp(0.0, 255.0) as u8;
    if a == 0 {
        return Color32::TRANSPARENT;
    }
    let ratio = a as f32 / base_a as f32;
    let ch = |v: u8| (v as f32 * ratio).round().clamp(0.0, a as f32) as u8;
    Color32::from_rgba_premultiplied(ch(c.r()), ch(c.g()), ch(c.b()), a)
}

#[inline]
pub(super) fn with_alpha_scaled(c: Color32, alpha_scale: f32) -> Color32 {
    linear_scale_alpha(c, alpha_scale)
}

// ==================== Step 3：桌面全域氛围皮肤（含 WCAG 对比度保底与日夜流转） ====================

#[inline]
fn srgb_to_linear(ch: u8) -> f32 {
    let v = ch as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub fn relative_luminance(c: Color32) -> f32 {
    0.2126 * srgb_to_linear(c.r()) + 0.7152 * srgb_to_linear(c.g()) + 0.0722 * srgb_to_linear(c.b())
}

/// 将前景色按透明度混合在实底背景色上，计算真实感知 WCAG 对比度（基于预合成透明叠色模型）。
pub fn wcag_contrast(fg: Color32, bg: Color32) -> f32 {
    let bg_r = bg.r() as f32;
    let bg_g = bg.g() as f32;
    let bg_b = bg.b() as f32;
    let a = fg.a() as f32 / 255.0;
    let blend = |f: u8, b: f32| -> u8 { ((f as f32 * a + b * (1.0 - a)).round().clamp(0.0, 255.0)) as u8 };
    let eff_fg = Color32::from_rgb(blend(fg.r(), bg_r), blend(fg.g(), bg_g), blend(fg.b(), bg_b));
    let l1 = relative_luminance(eff_fg);
    let l2 = relative_luminance(Color32::from_rgb(bg.r(), bg.g(), bg.b()));
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// 返回两色之间的 WCAG 2.0 相对亮度对比度（`1.0..=21.0`）。
pub fn wcag_contrast_ratio(a: Color32, b: Color32) -> f32 {
    wcag_contrast(a, b)
}

/// 在目标底色上校对前景可读性并返回 `(校正后颜色, 原始对比度, 是否进行了自动校正)`。
pub fn audit_color_contrast(fg: Color32, bg: Color32, min_ratio: f32) -> (Color32, f32, bool) {
    let raw_ratio = wcag_contrast(Color32::from_rgb(fg.r(), fg.g(), fg.b()), bg);
    let fixed = ensure_contrast_over(fg, bg, min_ratio);
    let adjusted = fixed.r() != fg.r() || fixed.g() != fg.g() || fixed.b() != fg.b();
    (fixed, raw_ratio, adjusted)
}

/// 若前景色在目标底面上不足 `min_ratio`，沿暗色或亮色方向柔和微调直到达标（首方向无法达标时自动切换另一极确保可读性）。
pub fn ensure_contrast_over(fg: Color32, bg: Color32, min_ratio: f32) -> Color32 {
    let opaque_fg = Color32::from_rgb(fg.r(), fg.g(), fg.b());
    if wcag_contrast(opaque_fg, bg) >= min_ratio {
        return fg;
    }
    let bg_lum = relative_luminance(bg);
    let light_pole = Color32::from_rgb(252, 249, 244);
    let dark_pole = Color32::from_rgb(20, 18, 16);
    let poles = if bg_lum < 0.35 {
        [light_pole, dark_pole]
    } else {
        [dark_pole, light_pole]
    };
    let mut best = poles[0];
    let mut best_ratio = wcag_contrast(best, bg);
    for target in poles {
        for step in 1..=24 {
            let t = step as f32 / 24.0;
            let cand = mix_rgb(opaque_fg, target, t);
            let ratio = wcag_contrast(cand, bg);
            if ratio >= min_ratio {
                return Color32::from_rgba_unmultiplied(cand.r(), cand.g(), cand.b(), fg.a());
            }
            if ratio > best_ratio {
                best = cand;
                best_ratio = ratio;
            }
        }
    }
    Color32::from_rgba_unmultiplied(best.r(), best.g(), best.b(), fg.a())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DesktopSkinPalette {
    pub is_dark: bool,
    pub is_dusk: bool,
    pub is_coastal: bool,
    pub is_frosted: bool,
    pub is_borderless_black: bool,
    pub is_fluid_cloud: bool,
    pub is_liquid_glass: bool,
    pub uses_backdrop_blur: bool,
    pub custom_opacity: bool,
    pub surface: Color32,
    pub surface_glass: Color32,
    pub bubble_surface: Color32,
    pub bubble_border: Color32,
    /// 双轨选中 Track A（容器/导航滑块）：在凹槽 `segmented_well` 之上悬浮亮起的实体胶囊底色
    pub selected_pill: Color32,
    pub selected_pill_border: Color32,
    pub selected_pill_shadow: Color32,
    /// 同源纸墨中性胶囊按钮底色（严格沿 `Paper -> Ink` 单轴插值，零杂色偏移）
    pub neutral_chip: Color32,
    pub neutral_chip_hover: Color32,
    /// 双轨选中 Track B（语义内容/条目）：极淡同源微底高亮
    pub selection_fill: Color32,
    pub surface_elevated: Color32,
    pub stage_card: Color32,
    pub stage_card_soft: Color32,
    pub stage_border: Color32,
    pub outer_border: Color32,
    pub inner_rim: Color32,
    pub shadow_rgba: Color32,
    pub hairline: Color32,
    pub hover_fill: Color32,
    pub segmented_well: Color32,
    pub rail_track: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub caramel: Color32,
    pub caramel_soft: Color32,
    pub primary_button_fill: Color32,
    pub sapphire: Color32,
    pub sapphire_soft: Color32,
    pub sage: Color32,
    pub sage_soft: Color32,
    pub coral: Color32,
    pub coral_soft: Color32,
    pub on_accent: Color32,
    pub slim_bar_bg: Color32,
    pub slim_bar_border: Color32,
    pub sea_shallow: Color32,
    pub sea_deep: Color32,
}

struct PaperInkSpec {
    paper: u32,
    ink: u32,
    accent: u32,
    button_fill: u32,
    glass_alpha: u8,
    frosted_white_pill: bool,
}

impl DesktopSkinPalette {
    /// 玄墨纯黑：`#000000` 无外框纯黑岛体 + `#161618` 卡片 + `#28282B` 按钮 + 原生语义彩。
    pub fn classic_black() -> Self {
        let segmented_well = Self::rgb(0x121214);
        let surface = Color32::BLACK;
        let stage_card_soft = Self::rgb(0x141416);
        let stage_card = Self::rgb(0x161618);
        let surface_elevated = Self::rgb(0x202024);
        let selected_pill = Self::rgb(0x2C2C30);
        let neutral_chip = Self::rgb(0x28282B);
        let neutral_chip_hover = Self::rgb(0x38383C);
        let rail_track = Self::rgb(0x242427);
        let stage_border = Self::rgb(0x26262A);
        let selected_pill_border = Self::rgb(0x3A3A40);
        let bubble_surface = Self::rgb(0x161618);
        let selection_fill = Self::rgb(0x18181B);
        let over_dark = Color32::BLACK;

        let readable = |color, ratio| {
            [
                segmented_well,
                surface,
                stage_card,
                surface_elevated,
                selected_pill,
                neutral_chip,
                selection_fill,
                bubble_surface,
                over_dark,
            ]
            .into_iter()
            .fold(color, |c, bg| ensure_contrast_over(c, bg, ratio))
        };

        let caramel = ensure_contrast_over(readable(Self::rgb(0x3EACF8), 4.5), rail_track, 3.2);
        let sapphire = readable(Self::rgb(0x52A2FF), 4.5);
        let sage = readable(Self::rgb(0x30D158), 4.5);
        let coral = readable(Self::rgb(0xFD685C), 4.5);
        let text_primary = readable(Color32::WHITE, 7.0);
        let text_secondary = readable(Self::rgb(0xB2B2BA), 4.6);
        let text_muted = ensure_contrast_over(readable(Self::rgb(0x9494A0), 4.5), rail_track, 3.2);

        Self {
            is_dark: true,
            is_dusk: false,
            is_coastal: false,
            is_frosted: false,
            is_borderless_black: true,
            is_fluid_cloud: false,
            is_liquid_glass: false,
            uses_backdrop_blur: false,
            custom_opacity: false,
            surface,
            surface_glass: Color32::BLACK,
            bubble_surface,
            bubble_border: stage_border,
            selected_pill,
            selected_pill_border,
            selected_pill_shadow: Color32::from_black_alpha(72),
            neutral_chip,
            neutral_chip_hover,
            selection_fill,
            surface_elevated,
            stage_card,
            stage_card_soft,
            stage_border,
            outer_border: Color32::TRANSPARENT,
            inner_rim: Color32::TRANSPARENT,
            shadow_rgba: Color32::from_black_alpha(52),
            hairline: Self::tint(Color32::WHITE, 22),
            hover_fill: Self::rgb(0x222226),
            segmented_well,
            rail_track,
            text_primary,
            text_secondary,
            text_muted,
            caramel,
            caramel_soft: mix_rgb(surface, caramel, 0.18),
            primary_button_fill: Self::rgb(0x0D4580),
            sapphire,
            sapphire_soft: mix_rgb(surface, sapphire, 0.18),
            sage,
            sage_soft: mix_rgb(surface, sage, 0.18),
            coral,
            coral_soft: mix_rgb(surface, coral, 0.18),
            on_accent: ensure_contrast_over(surface, caramel, 4.5),
            slim_bar_bg: Color32::BLACK,
            slim_bar_border: Color32::TRANSPARENT,
            sea_shallow: Color32::TRANSPARENT,
            sea_deep: Color32::TRANSPARENT,
        }
    }

    /// 流彩云境：无外框中性微灰雾底（默认最低 45% 半透、关闭背景模糊）+ 封面主色流光 + 光标散光与进度彗尾。
    pub fn fluid_cloud() -> Self {
        let mut skin = Self::from_dark_ladder(
            0x16171A, // segmented_well (spread 4)
            0x1E2024, // surface (spread 6)
            0x24262B, // stage_card_soft (spread 7)
            0x282A30, // stage_card (spread 8)
            0x32343A, // surface_elevated (spread 8)
            0x383A40, // selected_pill (spread 8)
            0x303238, // neutral_chip (spread 8)
            0x3E4046, // neutral_chip_hover (spread 8)
            0xF5F5F7, // ink
            0xC2C5CE, // secondary
            0xA2A5B0, // muted
            0x5CC8FF, // accent
            0x0369A1, // primary_button_fill (WCAG >= 4.5 with white ink)
            178,
        );
        skin.is_fluid_cloud = true;
        skin.uses_backdrop_blur = false;
        skin.surface_glass = Self::tint(Self::rgb(0x22242A), 115);
        skin.outer_border = Color32::TRANSPARENT;
        skin.inner_rim = Color32::TRANSPARENT;
        skin.slim_bar_border = Color32::TRANSPARENT;
        skin
    }

    /// 暖瓷奶霜：暖象牙棉纸 `#FFF3E4` -> 深焙可可墨 `#2E2016` 单轴同源阶梯（默认 100% 不透明、关闭背景模糊）。
    pub fn warm_porcelain() -> Self {
        Self::from_paper_ink_light(PaperInkSpec {
            paper: 0xFFF3E4,
            ink: 0x2E2016,
            accent: 0xD97218,
            button_fill: 0xB5541C,
            glass_alpha: 255,
            frosted_white_pill: false,
        })
    }

    /// 雪雾透璃：纯净无色差浅色冰白 `#F8F8FA` -> 深炭墨 `#16161A`（默认最低 45% 半透、关闭背景模糊）。
    pub fn mist_mica() -> Self {
        let mut skin = Self::from_paper_ink_light(PaperInkSpec {
            paper: 0xF8F8FA,
            ink: 0x16161A,
            accent: 0x0A70E6,
            button_fill: 0x0A70E6,
            glass_alpha: 162,
            frosted_white_pill: true,
        });
        skin.is_frosted = true;
        skin.uses_backdrop_blur = false;
        skin.surface_glass = Self::tint(skin.surface, 115);
        // 半透叠深黑壁纸时维持深墨正文对比度 >= 7.0
        skin.text_primary = Color32::from_rgb(10, 12, 16);
        skin.inner_rim = Self::rgb(0xFFFFFF);
        skin
    }

    /// 黄昏暖琥（晨昏随行傍晚过渡）：柔暮暖纸 `#FBF3EC` -> 暮褐深墨 `#2B1F1A` 单轴同源。
    pub fn amber_dusk() -> Self {
        let mut skin = Self::from_paper_ink_light(PaperInkSpec {
            paper: 0xFBF3EC,
            ink: 0x2B1F1A,
            accent: 0xBE4F34,
            button_fill: 0xBE4F34,
            glass_alpha: 238,
            frosted_white_pill: false,
        });
        skin.is_dusk = true;
        skin
    }

    /// 夜幕暗璃：深空灰烟熏透璃 `#1C1C1E` + 提亮次要灰字 `#C4C4CE` + 晴空蓝 `#3EACFA`（默认最低 45% 半透、关闭背景模糊）。
    pub fn mocha_night() -> Self {
        let mut skin = Self::from_dark_ladder(
            0x141416, // segmented_well
            0x1C1C1E, // surface
            0x202023, // stage_card_soft
            0x242427, // stage_card
            0x2A2A2E, // surface_elevated
            0x323236, // selected_pill
            0x2E2E32, // neutral_chip
            0x3B3B40, // neutral_chip_hover
            0xF5F5F7, // ink
            0xC4C4CE, // secondary (lifted for translucent dark glass legibility)
            0xA2A2AC, // muted
            0x3EACFA, // accent
            0x2563EB, // primary_button_fill
            232,
        );
        skin.uses_backdrop_blur = false;
        skin.surface_glass = Self::tint(skin.surface, 115);
        skin
    }

    /// 绯樱轻雾：浅绯樱纸 `#FDF2F5` -> 梅红雅墨 `#2A1820` 单轴同源阶梯 + 绯梅点睛 `#C43B6A`（默认 100% 不透明、关闭背景模糊）。
    pub fn sakura_mist() -> Self {
        Self::from_paper_ink_light(PaperInkSpec {
            paper: 0xFDF2F5,
            ink: 0x2A1820,
            accent: 0xC43B6A,
            button_fill: 0xC43B6A,
            glass_alpha: 255,
            frosted_white_pill: true,
        })
    }

    /// 液态玻璃：iOS 26 通透液态玻璃（清透冰晶纸 `#F5F8FD` -> 深曜石墨 `#111622` + 默认最低 45% 半透、关闭背景模糊 + 非对称棱镜高光边 + 动态光标折光）。
    pub fn liquid_glass() -> Self {
        let mut skin = Self::from_paper_ink_light(PaperInkSpec {
            paper: 0xF5F8FD,
            ink: 0x111622,
            accent: 0x007AFF,
            button_fill: 0x0068E0,
            glass_alpha: 162,
            frosted_white_pill: true,
        });
        skin.uses_backdrop_blur = false;
        skin.surface_glass = Self::tint(skin.surface, 115);
        skin.is_frosted = true;
        skin.is_liquid_glass = true;
        skin.is_coastal = false;
        // 确保在半透叠深黑壁纸下正文仍严格 >= 7.0
        skin.text_primary = Color32::from_rgb(9, 13, 22);
        skin.outer_border = Color32::from_rgba_unmultiplied(255, 255, 255, 212);
        skin.inner_rim = Color32::from_rgba_unmultiplied(255, 255, 255, 240);
        skin.stage_card = Color32::from_rgb(249, 251, 255);
        skin.segmented_well = Color32::from_rgb(237, 240, 245);
        skin.selected_pill = Color32::WHITE;
        skin.selected_pill_border = Color32::from_rgb(218, 223, 232);
        skin.shadow_rgba = Color32::from_rgba_unmultiplied(12, 24, 48, 26);
        skin
    }

    fn rgb(hex: u32) -> Color32 {
        Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
    }

    fn tint(color: Color32, opacity: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), opacity)
    }

    /// 浅色系严格沿 `Paper -> Ink` 单轴插值生成全部中性容器、胶囊、边框与字色（色相偏移恒为 0°）。
    fn from_paper_ink_light(spec: PaperInkSpec) -> Self {
        let paper = Self::rgb(spec.paper);
        let ink = Self::rgb(spec.ink);
        let raw_accent = Self::rgb(spec.accent);
        let step = |t: f32| mix_rgb(paper, ink, t);

        let surface_elevated = if spec.frosted_white_pill {
            Color32::WHITE
        } else {
            mix_rgb(paper, Color32::WHITE, 0.55)
        };
        let stage_card_soft = step(0.026);
        let stage_card = step(0.044);
        let segmented_well = step(0.058);
        let hover_fill = step(0.075);
        let neutral_chip = step(0.108);
        let neutral_chip_hover = step(0.155);
        let selected_pill = if spec.frosted_white_pill {
            Color32::WHITE
        } else {
            step(0.108)
        };
        let selected_pill_border = if spec.frosted_white_pill {
            step(0.115)
        } else {
            step(0.165)
        };
        let selection_fill = step(0.055);
        let stage_border = step(0.105);
        let outer_border = step(0.142);
        let bubble_surface = mix_rgb(paper, Color32::WHITE, 0.40);
        let bubble_border = step(0.135);
        let over_dark = mix_rgb(Color32::BLACK, paper, f32::from(spec.glass_alpha) / 255.0);

        let readable = |color, ratio| {
            [
                paper,
                surface_elevated,
                stage_card,
                segmented_well,
                selected_pill,
                neutral_chip,
                selection_fill,
                bubble_surface,
                over_dark,
            ]
            .into_iter()
            .fold(color, |c, bg| ensure_contrast_over(c, bg, ratio))
        };

        let accent = readable(raw_accent, 4.5);
        let sapphire = readable(Self::rgb(0x1D65C1), 4.5);
        let sage = readable(Self::rgb(0x1E754A), 4.5);
        let coral = readable(Self::rgb(0xC4343A), 4.5);
        let white = Self::rgb(0xFCFDFF);
        let primary_button_fill = Self::rgb(spec.button_fill);

        Self {
            is_dark: false,
            is_dusk: false,
            is_coastal: false,
            is_frosted: false,
            is_borderless_black: false,
            is_fluid_cloud: false,
            is_liquid_glass: false,
            uses_backdrop_blur: false,
            custom_opacity: false,
            surface: paper,
            surface_glass: Self::tint(paper, spec.glass_alpha),
            bubble_surface,
            bubble_border,
            selected_pill,
            selected_pill_border,
            selected_pill_shadow: if spec.frosted_white_pill {
                Self::tint(Self::rgb(0x14141A), 14)
            } else {
                Color32::TRANSPARENT
            },
            neutral_chip,
            neutral_chip_hover,
            selection_fill,
            surface_elevated,
            stage_card,
            stage_card_soft,
            stage_border,
            outer_border,
            inner_rim: mix_rgb(paper, Color32::WHITE, 0.65),
            shadow_rgba: Self::tint(Self::rgb(0x151820), 22),
            hairline: Self::tint(ink, 24),
            hover_fill,
            segmented_well,
            rail_track: step(0.135),
            text_primary: readable(ink, 7.0),
            text_secondary: readable(step(0.68), 4.6),
            text_muted: readable(step(0.56), 4.5),
            caramel: accent,
            caramel_soft: mix_rgb(paper, accent, 0.11),
            primary_button_fill,
            sapphire,
            sapphire_soft: mix_rgb(paper, sapphire, 0.11),
            sage,
            sage_soft: mix_rgb(paper, sage, 0.11),
            coral,
            coral_soft: mix_rgb(paper, coral, 0.11),
            on_accent: ensure_contrast_over(white, accent, 4.5),
            slim_bar_bg: Self::tint(paper, 246),
            slim_bar_border: outer_border,
            sea_shallow: Color32::TRANSPARENT,
            sea_deep: Color32::TRANSPARENT,
        }
    }

    /// 深色系严格保持纯粹中性暗灰递增亮度阶梯（容器零杂色染色，满足 WCAG AA/AAA）。
    #[allow(clippy::too_many_arguments)]
    fn from_dark_ladder(
        well_hex: u32,
        surface_hex: u32,
        card_soft_hex: u32,
        card_hex: u32,
        elevated_hex: u32,
        pill_hex: u32,
        chip_hex: u32,
        chip_hover_hex: u32,
        ink_hex: u32,
        secondary_hex: u32,
        muted_hex: u32,
        accent_hex: u32,
        button_fill_hex: u32,
        glass_alpha: u8,
    ) -> Self {
        let segmented_well = Self::rgb(well_hex);
        let surface = Self::rgb(surface_hex);
        let stage_card_soft = Self::rgb(card_soft_hex);
        let stage_card = Self::rgb(card_hex);
        let surface_elevated = Self::rgb(elevated_hex);
        let selected_pill = Self::rgb(pill_hex);
        let neutral_chip = Self::rgb(chip_hex);
        let neutral_chip_hover = Self::rgb(chip_hover_hex);
        let ink = Self::rgb(ink_hex);
        let raw_accent = Self::rgb(accent_hex);
        let bubble_surface = mix_rgb(surface, stage_card, 0.65);
        let selection_fill = mix_rgb(surface, ink, 0.085);
        let over_dark = mix_rgb(Color32::BLACK, surface, f32::from(glass_alpha) / 255.0);

        let readable = |color, ratio| {
            [
                segmented_well,
                surface,
                stage_card,
                surface_elevated,
                selected_pill,
                neutral_chip,
                selection_fill,
                bubble_surface,
                over_dark,
            ]
            .into_iter()
            .fold(color, |c, bg| ensure_contrast_over(c, bg, ratio))
        };

        let accent = readable(raw_accent, 4.5);
        let sapphire = readable(Self::rgb(0x5EB0FF), 4.5);
        let sage = readable(Self::rgb(0x4ED48A), 4.5);
        let coral = readable(Self::rgb(0xFF7B78), 4.5);
        let rail_track = mix_rgb(stage_card, ink, 0.085);
        let stage_border = mix_rgb(stage_card, ink, 0.075);
        let outer_border = mix_rgb(stage_card, ink, 0.115);
        let selected_pill_border = mix_rgb(selected_pill, ink, 0.105);

        Self {
            is_dark: true,
            is_dusk: false,
            is_coastal: false,
            is_frosted: false,
            is_borderless_black: false,
            is_fluid_cloud: false,
            is_liquid_glass: false,
            uses_backdrop_blur: false,
            custom_opacity: false,
            surface,
            surface_glass: Self::tint(surface, glass_alpha),
            bubble_surface,
            bubble_border: stage_border,
            selected_pill,
            selected_pill_border,
            selected_pill_shadow: Color32::from_black_alpha(64),
            neutral_chip,
            neutral_chip_hover,
            selection_fill,
            surface_elevated,
            stage_card,
            stage_card_soft,
            stage_border,
            outer_border,
            inner_rim: outer_border,
            shadow_rgba: Color32::from_black_alpha(48),
            hairline: Self::tint(ink, 22),
            hover_fill: mix_rgb(stage_card, neutral_chip, 0.65),
            segmented_well,
            rail_track,
            text_primary: readable(ink, 7.0),
            text_secondary: readable(Self::rgb(secondary_hex), 4.6),
            text_muted: ensure_contrast_over(readable(Self::rgb(muted_hex), 4.5), rail_track, 3.2),
            caramel: ensure_contrast_over(accent, rail_track, 3.2),
            caramel_soft: mix_rgb(surface, accent, 0.16),
            primary_button_fill: Self::rgb(button_fill_hex),
            sapphire,
            sapphire_soft: mix_rgb(surface, sapphire, 0.16),
            sage,
            sage_soft: mix_rgb(surface, sage, 0.16),
            coral,
            coral_soft: mix_rgb(surface, coral, 0.16),
            on_accent: ensure_contrast_over(surface, accent, 4.5),
            slim_bar_bg: Self::tint(surface, 244),
            slim_bar_border: outer_border,
            sea_shallow: Color32::TRANSPARENT,
            sea_deep: Color32::TRANSPARENT,
        }
    }

    /// 返回实心主操作按钮的 `(按钮底色, 按钮文字/图标色)`：
    /// 深色主题下将清亮文字强调色映射为饱满宝石底色（如夜幕暗璃 `#2563EB`、玄墨纯黑 `#0D4580`）配锐利白字，保证 WCAG >= 4.5:1。
    pub(crate) fn primary_action_colors(&self, accent: Color32) -> (Color32, Color32) {
        let white = Self::rgb(0xFCFDFF);
        let button = if accent == self.caramel {
            self.primary_button_fill
        } else if self.is_dark && accent == self.sapphire {
            Self::rgb(0x2563EB)
        } else if self.is_dark && accent == self.sage {
            Self::rgb(0x15803D)
        } else if self.is_dark && accent == self.coral {
            Self::rgb(0xDC2626)
        } else {
            Color32::from_rgb(accent.r(), accent.g(), accent.b())
        };
        let seed = if relative_luminance(button) > 0.36 {
            Color32::from_rgb(18, 18, 24)
        } else {
            white
        };
        (button, ensure_contrast_over(seed, button, 4.5))
    }

    pub(crate) fn workbench_accent(&self, color: Color32) -> Color32 {
        ensure_contrast_over(color, self.surface, 4.5)
    }

    #[allow(dead_code)]
    pub(crate) fn workbench_control_outline(&self) -> Color32 {
        if self.is_dark { Self::rgb(0x6D7587) } else { self.stage_border }
    }

    pub(crate) fn reminder_accent(&self, icon: PawBagIcon) -> Color32 {
        self.workbench_accent(event_icon_colors(icon).0)
    }

    fn pack_rgb(raw: &str, fallback: Color32) -> Color32 {
        pawkit_core::parse_hex_rgba(raw)
            .map(|[r, g, b, _]| Color32::from_rgb(r, g, b))
            .unwrap_or(fallback)
    }

    fn color32_hex(c: Color32) -> u32 {
        (u32::from(c.r()) << 16) | (u32::from(c.g()) << 8) | u32::from(c.b())
    }

    fn opaque_over(rgba: [u8; 4], backdrop: Color32) -> Color32 {
        let [r, g, b, a] = rgba;
        let solid = Color32::from_rgb(r, g, b);
        if a == 255 {
            solid
        } else {
            mix_rgb(backdrop, solid, f32::from(a) / 255.0)
        }
    }

    fn ensure_contrast_over_both(fg: Color32, bg1: Color32, bg2: Color32, min_ratio: f32) -> Color32 {
        let opaque_fg = Color32::from_rgb(fg.r(), fg.g(), fg.b());
        let c1 = ensure_contrast_over(opaque_fg, bg1, min_ratio);
        let c2 = ensure_contrast_over(c1, bg2, min_ratio);
        if wcag_contrast(c2, bg1) >= min_ratio && wcag_contrast(c2, bg2) >= min_ratio {
            return c2;
        }
        let r1 = ensure_contrast_over(opaque_fg, bg2, min_ratio);
        let r2 = ensure_contrast_over(r1, bg1, min_ratio);
        if wcag_contrast(r2, bg1) >= min_ratio && wcag_contrast(r2, bg2) >= min_ratio {
            return r2;
        }
        let white = Color32::from_rgb(252, 253, 255);
        let black = Color32::from_rgb(16, 16, 18);
        let min_score = |c: Color32| wcag_contrast(c, bg1).min(wcag_contrast(c, bg2));
        if min_score(white) >= min_score(black) {
            white
        } else {
            black
        }
    }

    /// 由声明式外部主题包 `.pawtheme.json`（`PawThemePack`）派生完整的 45 字段桌面皮肤色板，
    /// 复用纸墨/暗阶推导并强制执行 WCAG 对比度与关键表面不透明守卫。
    pub fn from_theme_pack(pack: &pawkit_core::PawThemePack) -> Self {
        let is_dark = pack.mode == pawkit_core::ThemeMode::Dark;
        let default_paper = if is_dark {
            Self::rgb(0x1C1C1E)
        } else {
            Self::rgb(0xFFF3E4)
        };
        let default_ink = if is_dark {
            Self::rgb(0xF5F5F7)
        } else {
            Self::rgb(0x2E2016)
        };
        let default_accent = if is_dark {
            Self::rgb(0x3EACFA)
        } else {
            Self::rgb(0xD97218)
        };

        let paper = Self::pack_rgb(&pack.paper, default_paper);
        let ink = Self::pack_rgb(&pack.ink, default_ink);
        let accent = Self::pack_rgb(&pack.accent, default_accent);
        let button_fill = pack
            .primary_button_fill
            .as_deref()
            .and_then(pawkit_core::parse_hex_rgba)
            .map(|[r, g, b, _]| Color32::from_rgb(r, g, b))
            .unwrap_or(accent);
        let ladder_glass_alpha = pack.glass_alpha.max(180);

        let mut skin = match pack.mode {
            pawkit_core::ThemeMode::Light => Self::from_paper_ink_light(PaperInkSpec {
                paper: Self::color32_hex(paper),
                ink: Self::color32_hex(ink),
                accent: Self::color32_hex(accent),
                button_fill: Self::color32_hex(button_fill),
                glass_alpha: ladder_glass_alpha,
                frosted_white_pill: pack.uses_backdrop_blur,
            }),
            pawkit_core::ThemeMode::Dark => {
                let well = if paper.r().max(paper.g()).max(paper.b()) <= 12 {
                    mix_rgb(paper, ink, 0.065)
                } else {
                    mix_rgb(paper, Color32::BLACK, 0.28)
                };
                let card_soft = mix_rgb(paper, ink, 0.025);
                let card = mix_rgb(paper, ink, 0.048);
                let elevated = mix_rgb(paper, ink, 0.080);
                let pill = mix_rgb(paper, ink, 0.115);
                let chip = mix_rgb(paper, ink, 0.095);
                let chip_hover = mix_rgb(paper, ink, 0.145);
                let secondary = mix_rgb(paper, ink, 0.78);
                let muted = mix_rgb(paper, ink, 0.62);
                Self::from_dark_ladder(
                    Self::color32_hex(well),
                    Self::color32_hex(paper),
                    Self::color32_hex(card_soft),
                    Self::color32_hex(card),
                    Self::color32_hex(elevated),
                    Self::color32_hex(pill),
                    Self::color32_hex(chip),
                    Self::color32_hex(chip_hover),
                    Self::color32_hex(ink),
                    Self::color32_hex(secondary),
                    Self::color32_hex(muted),
                    Self::color32_hex(accent),
                    Self::color32_hex(button_fill),
                    ladder_glass_alpha,
                )
            }
        };

        skin.uses_backdrop_blur = pack.uses_backdrop_blur;
        skin.is_borderless_black = pack.is_borderless_black;
        if skin.is_borderless_black {
            skin.outer_border = Color32::TRANSPARENT;
            skin.inner_rim = Color32::TRANSPARENT;
            skin.slim_bar_border = Color32::TRANSPARENT;
        }

        // 先应用 surface 覆写，使后续半透明覆写色可基于最终表面色稳定合成。
        if let Some(rgba) = pack
            .overrides
            .get("surface")
            .and_then(|raw| pawkit_core::parse_hex_rgba(raw))
        {
            skin.surface = Color32::from_rgb(rgba[0], rgba[1], rgba[2]);
        }

        let base_surface = skin.surface;
        for (key, raw) in &pack.overrides {
            let Some(rgba) = pawkit_core::parse_hex_rgba(raw) else {
                continue;
            };
            let solid = Self::opaque_over(rgba, base_surface);
            match key.as_str() {
                "surface" => {}
                "stage_card" => skin.stage_card = solid,
                "stage_border" => skin.stage_border = solid,
                "text_primary" => skin.text_primary = Color32::from_rgb(rgba[0], rgba[1], rgba[2]),
                "text_secondary" => {
                    skin.text_secondary = Color32::from_rgb(rgba[0], rgba[1], rgba[2])
                }
                "text_muted" => skin.text_muted = Color32::from_rgb(rgba[0], rgba[1], rgba[2]),
                "caramel" => skin.caramel = Color32::from_rgb(rgba[0], rgba[1], rgba[2]),
                "sapphire" => skin.sapphire = Color32::from_rgb(rgba[0], rgba[1], rgba[2]),
                "sage" => skin.sage = Color32::from_rgb(rgba[0], rgba[1], rgba[2]),
                "coral" => skin.coral = Color32::from_rgb(rgba[0], rgba[1], rgba[2]),
                "bubble_surface" => skin.bubble_surface = solid,
                "bubble_border" => skin.bubble_border = solid,
                "primary_button_fill" => skin.primary_button_fill = solid,
                "segmented_well" => skin.segmented_well = solid,
                "selected_pill" => skin.selected_pill = solid,
                _ => {}
            }
        }

        // 强制核心表面与边框不透明，并确保 surface / stage_card 不落入无法达到 7.0 对比度的中灰死区。
        skin.surface = Color32::from_rgb(skin.surface.r(), skin.surface.g(), skin.surface.b());
        skin.stage_card =
            Color32::from_rgb(skin.stage_card.r(), skin.stage_card.g(), skin.stage_card.b());
        skin.bubble_surface = Color32::from_rgb(
            skin.bubble_surface.r(),
            skin.bubble_surface.g(),
            skin.bubble_surface.b(),
        );
        skin.stage_border = Color32::from_rgb(
            skin.stage_border.r(),
            skin.stage_border.g(),
            skin.stage_border.b(),
        );
        skin.primary_button_fill = Color32::from_rgb(
            skin.primary_button_fill.r(),
            skin.primary_button_fill.g(),
            skin.primary_button_fill.b(),
        );

        let mode_pole = if skin.is_dark {
            Color32::from_rgb(252, 249, 244)
        } else {
            Color32::from_rgb(20, 18, 16)
        };
        let bg_anchor = if skin.is_dark {
            Color32::from_rgb(16, 16, 18)
        } else {
            Color32::from_rgb(248, 248, 250)
        };
        for bg in [&mut skin.surface, &mut skin.stage_card] {
            if wcag_contrast(mode_pole, *bg) < 7.2 {
                for step in 1..=24 {
                    let cand = mix_rgb(*bg, bg_anchor, step as f32 / 24.0);
                    if wcag_contrast(mode_pole, cand) >= 7.2 {
                        *bg = cand;
                        break;
                    }
                }
            }
        }

        // 强制 WCAG 对比度护栏：正文 >= 7.0，次级/强调色 >= 4.5（同时覆盖 surface 与 stage_card）。
        skin.text_primary =
            Self::ensure_contrast_over_both(skin.text_primary, skin.surface, skin.stage_card, 7.0);
        skin.text_secondary = Self::ensure_contrast_over_both(
            skin.text_secondary,
            skin.surface,
            skin.stage_card,
            4.5,
        );
        skin.text_muted =
            Self::ensure_contrast_over_both(skin.text_muted, skin.surface, skin.stage_card, 4.5);
        skin.caramel =
            Self::ensure_contrast_over_both(skin.caramel, skin.surface, skin.stage_card, 4.5);
        skin.sapphire =
            Self::ensure_contrast_over_both(skin.sapphire, skin.surface, skin.stage_card, 4.5);
        skin.sage =
            Self::ensure_contrast_over_both(skin.sage, skin.surface, skin.stage_card, 4.5);
        skin.coral =
            Self::ensure_contrast_over_both(skin.coral, skin.surface, skin.stage_card, 4.5);

        // 强制 on_accent 在 caramel 与 primary_button_fill 上均满足 WCAG >= 4.5。
        let light_ink = Color32::from_rgb(252, 253, 255);
        let dark_ink = Color32::from_rgb(20, 18, 16);
        let ink_candidates = [light_ink, dark_ink, Color32::WHITE, Color32::BLACK];
        if let Some(&ink_col) = ink_candidates.iter().find(|&&ink_col| {
            wcag_contrast(ink_col, skin.caramel) >= 4.5
                && wcag_contrast(ink_col, skin.primary_button_fill) >= 4.5
        }) {
            skin.on_accent = ink_col;
        } else {
            let ink_col = ink_candidates
                .iter()
                .copied()
                .find(|&c| wcag_contrast(c, skin.caramel) >= 4.5)
                .unwrap_or_else(|| {
                    if wcag_contrast(Color32::WHITE, skin.caramel)
                        >= wcag_contrast(Color32::BLACK, skin.caramel)
                    {
                        Color32::WHITE
                    } else {
                        Color32::BLACK
                    }
                });
            skin.on_accent = ink_col;
            skin.primary_button_fill =
                ensure_contrast_over(skin.primary_button_fill, skin.on_accent, 4.5);
        }

        // 回写依赖 surface 与强调色的派生色。
        skin.surface_glass = Self::tint(skin.surface, pack.glass_alpha);
        skin.slim_bar_bg = Self::tint(skin.surface, if skin.is_dark { 244 } else { 246 });
        let soft_t = if skin.is_dark { 0.16 } else { 0.11 };
        skin.caramel_soft = mix_rgb(skin.surface, skin.caramel, soft_t);
        skin.sapphire_soft = mix_rgb(skin.surface, skin.sapphire, soft_t);
        skin.sage_soft = mix_rgb(skin.surface, skin.sage, soft_t);
        skin.coral_soft = mix_rgb(skin.surface, skin.coral, soft_t);

        skin
    }

    pub fn apply_user_surface_overrides(
        &mut self,
        opacity_pct: Option<u8>,
        blur_override: Option<bool>,
    ) {
        if let Some(blur) = blur_override {
            self.uses_backdrop_blur = blur;
        }
        if let Some(pct) = opacity_pct {
            let clamped = pct.clamp(45, 100);
            let alpha = ((f32::from(clamped) / 100.0) * 255.0)
                .round()
                .clamp(115.0, 255.0) as u8;
            let [r, g, b, _] = self.surface_glass.to_srgba_unmultiplied();
            self.surface_glass = Color32::from_rgba_unmultiplied(r, g, b, alpha);
            self.custom_opacity = true;
        }
    }

    pub fn resolve(preset: DesktopSkinPreset, minute_of_day: u16, system_dark: bool) -> Self {
        match preset {
            DesktopSkinPreset::ClassicBlack => Self::classic_black(),
            DesktopSkinPreset::WarmPorcelain => Self::warm_porcelain(),
            DesktopSkinPreset::MistMica => Self::mist_mica(),
            DesktopSkinPreset::MochaNight => Self::mocha_night(),
            DesktopSkinPreset::FluidCloud => Self::fluid_cloud(),
            DesktopSkinPreset::SakuraMist => Self::sakura_mist(),
            DesktopSkinPreset::LiquidGlass => Self::liquid_glass(),
            DesktopSkinPreset::FollowDaylight => {
                if system_dark {
                    Self::classic_black()
                } else {
                    let m = minute_of_day % 1440;
                    if (360..570).contains(&m) {
                        // 06:00 - 09:30 雪雾晨光
                        Self::mist_mica()
                    } else if (570..1050).contains(&m) {
                        // 09:30 - 17:30 暖瓷日间
                        Self::warm_porcelain()
                    } else if (1050..1170).contains(&m) {
                        // 17:30 - 19:30 黄昏暖琥
                        Self::amber_dusk()
                    } else {
                        // 19:30 - 06:00 玄墨纯黑夜
                        Self::classic_black()
                    }
                }
            }
        }
    }
}

const DESKTOP_SKIN_KEY: &str = "peeko_active_desktop_skin";
const CUSTOM_THEME_OVERRIDE_KEY: &str = "peeko_custom_theme_override";
const CUSTOM_THEME_ACTIVE_KEY: &str = "peeko_custom_theme_active";
const ACTIVE_PAW_COLOR_KEY: &str = "peeko_active_paw_color";

#[inline]
pub fn set_desktop_skin(ctx: &egui::Context, skin: DesktopSkinPalette) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(DESKTOP_SKIN_KEY), skin));
}

#[inline]
pub fn active_desktop_skin(ctx: &egui::Context) -> DesktopSkinPalette {
    ctx.data(|d| d.get_temp::<DesktopSkinPalette>(egui::Id::new(DESKTOP_SKIN_KEY)))
        .unwrap_or_else(DesktopSkinPalette::classic_black)
}

#[inline]
pub fn set_custom_theme_override(ctx: &egui::Context, pack: Option<DesktopSkinPalette>) {
    ctx.data_mut(|d| {
        let id = egui::Id::new(CUSTOM_THEME_OVERRIDE_KEY);
        match pack {
            Some(pal) => d.insert_temp(id, pal),
            None => d.remove::<DesktopSkinPalette>(id),
        }
        d.insert_temp(egui::Id::new(CUSTOM_THEME_ACTIVE_KEY), pack.is_some());
    });
}

#[inline]
pub fn is_custom_theme_active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new(CUSTOM_THEME_ACTIVE_KEY)))
        .unwrap_or(false)
}

pub fn resolve_effective_desktop_skin(
    ctx: &egui::Context,
    settings: &crate::config::Settings,
    minute_of_day: u16,
    system_dark: bool,
) -> DesktopSkinPalette {
    let mut skin = if settings.custom_theme_pack_id.is_some() {
        if let Some(pal) = ctx.data(|d| {
            d.get_temp::<DesktopSkinPalette>(egui::Id::new(CUSTOM_THEME_OVERRIDE_KEY))
        }) {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(CUSTOM_THEME_ACTIVE_KEY), true));
            pal
        } else {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(CUSTOM_THEME_ACTIVE_KEY), false));
            DesktopSkinPalette::resolve(settings.desktop_skin, minute_of_day, system_dark)
        }
    } else {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(CUSTOM_THEME_ACTIVE_KEY), false));
        DesktopSkinPalette::resolve(settings.desktop_skin, minute_of_day, system_dark)
    };
    skin.apply_user_surface_overrides(
        settings.desktop_skin_opacity_pct,
        settings.desktop_skin_blur_override,
    );
    skin
}

#[inline]
pub fn set_active_paw_color(ctx: &egui::Context, color: PawColor) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(ACTIVE_PAW_COLOR_KEY), color));
}

#[inline]
pub fn active_paw_color(ctx: &egui::Context) -> PawColor {
    ctx.data(|d| d.get_temp::<PawColor>(egui::Id::new(ACTIVE_PAW_COLOR_KEY)))
        .unwrap_or_default()
}
