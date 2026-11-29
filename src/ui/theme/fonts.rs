//! 字号体系、字重映射、卡片柔影与零拷贝系统字体装载。

use super::palettes::cream_visuals;
use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Pos2, Rect, Vec2,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Light,
    Regular,
    Medium,
    Bold,
}

impl Weight {
    /// 历史名称别名，底层严格映射到 HarmonyOS Sans SC Medium (500)。
    #[allow(non_upper_case_globals)]
    pub const Semibold: Self = Self::Medium;
}

pub(crate) const DT_LIGHT_FAMILY: &str = "dt-light";
pub(crate) const DT_REGULAR_FAMILY: &str = "dt-regular";
pub(crate) const DT_MEDIUM_FAMILY: &str = "dt-medium";
pub(crate) const DT_BOLD_FAMILY: &str = "dt-bold";

/// 保留用于历史调用点兼容；新代码统一使用 `theme::typography::{tfont, sfont, tformat}`。
#[inline]
pub fn readable_font_size(size: f32) -> f32 {
    if size < 13.0 {
        11.8 + (size - 9.5).max(0.0) * 0.54
    } else {
        size + 0.5
    }
}

pub fn font(size: f32, w: Weight) -> FontId {
    let s = readable_font_size(size);
    let safe_w = match w {
        Weight::Bold if s < 14.0 => Weight::Medium,
        other => other,
    };
    FontId::new(s, super::typography::family_for_weight(safe_w))
}

/// 当用户把桌面猫咪缩小（如 `65%`）时，逆向补偿舞台悬浮文字与胶囊比例，
/// 让猫咪小巧不占地的同时，状态条、底部胶囊栏、气泡和抽屉始终保持 100% 清晰原生字号。
#[inline]
pub fn stage_ui_scale(stage_scale: f32) -> f32 {
    let s = stage_scale.clamp(0.65, 1.25);
    if s < 1.0 {
        (1.0 / s).clamp(1.0, 1.54)
    } else {
        1.0
    }
}

/// 兼容旧舞台字体包装（新代码请使用 `tfont(Surface::Bubble | Surface::Stage, role, ui_scale)`）。
#[inline]
pub fn stage_font(size: f32, w: Weight, ui_scale: f32) -> FontId {
    let base = readable_font_size(size);
    let scaled = base * ui_scale;
    let safe_w = match w {
        Weight::Bold if base < 14.0 => Weight::Medium,
        other => other,
    };
    FontId::new(scaled, super::typography::family_for_weight(safe_w))
}

/// 兼容旧百宝袋字体包装（新代码请使用 `tfont(Surface::Panel | Surface::Capsule, role, ui_scale)`）。
#[inline]
pub fn paw_font(size: f32, w: Weight, ui_scale: f32) -> FontId {
    let optical = size.max(8.0);
    let scaled = optical * ui_scale;
    let safe_w = match w {
        Weight::Bold if optical < 12.0 => Weight::Medium,
        other => other,
    };
    FontId::new(scaled, super::typography::family_for_weight(safe_w))
}

/// 兼容旧等宽字体包装（仅代码/密钥/色值请使用 `tfont(..., TypeRole::Code, ui_scale)`）。
#[inline]
pub fn paw_mono_font(size: f32, ui_scale: f32) -> FontId {
    FontId::monospace(size.max(8.0) * ui_scale)
}

/// 兼容旧设置中心字体包装（新代码请使用 `sfont(TypeRole::...)`）。
#[inline]
pub fn settings_font(size: f32, w: Weight) -> FontId {
    let optical = size.max(9.8);
    let safe_w = match w {
        Weight::Bold if optical < 12.0 => Weight::Medium,
        other => other,
    };
    FontId::new(optical, super::typography::family_for_weight(safe_w))
}

/// 兼容旧设置中心等宽字体包装（新代码请使用 `sfont(TypeRole::Code)`）。
#[inline]
pub fn settings_mono_font(size: f32) -> FontId {
    FontId::monospace(size.max(9.8))
}

pub(crate) fn compact_clock_font(ui_scale: f32) -> FontId {
    super::typography::tfont(
        super::typography::Surface::Capsule,
        super::typography::TypeRole::Headline,
        ui_scale,
    )
}

pub(crate) fn compact_music_font(ui_scale: f32) -> FontId {
    super::typography::tfont_w(
        super::typography::Surface::Capsule,
        super::typography::TypeRole::Callout,
        Weight::Medium,
        ui_scale,
    )
}

/// 将文字排版原点严格吸附到物理整像素网格，杜绝亚像素半格偏移导致的双线性插值发虚。
#[inline]
pub fn paint_crisp_galley(
    painter: &egui::Painter,
    pos: Pos2,
    galley: Arc<egui::Galley>,
    color: Color32,
) {
    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let snapped = Pos2::new((pos.x * ppp).round() / ppp, (pos.y * ppp).round() / ppp);
    painter.galley(snapped, galley, color);
}

/// 为指定 `egui::Style` 注入清晰易读的基础 `TextStyle` 字号表（统一接入 `TypeSystem v2` 语义字阶）。
pub fn apply_base_text_styles(style: &mut egui::Style, ui_scale: f32) {
    use super::typography::{tfont, Surface, TypeRole};
    use egui::TextStyle;
    style.text_styles.insert(
        TextStyle::Small,
        tfont(Surface::Settings, TypeRole::Footnote, ui_scale),
    );
    style.text_styles.insert(
        TextStyle::Body,
        tfont(Surface::Settings, TypeRole::Body, ui_scale),
    );
    style.text_styles.insert(
        TextStyle::Button,
        tfont(Surface::Panel, TypeRole::Headline, ui_scale),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        tfont(Surface::Settings, TypeRole::Code, ui_scale),
    );
    style.text_styles.insert(
        TextStyle::Heading,
        tfont(Surface::Settings, TypeRole::Title1, ui_scale),
    );
}

fn build_card_shadow_shapes(rect: Rect, radius: f32) -> Vec<egui::Shape> {
    [(11.0f32, 4u8), (8.0, 7), (5.5, 10), (3.2, 13), (1.4, 16)]
        .into_iter()
        .map(|(grow, alpha)| {
            let r = Rect::from_min_max(
                rect.min - Vec2::new(grow * 0.50, grow * 0.22),
                rect.max + Vec2::new(grow * 0.50, grow * 0.85),
            );
            egui::Shape::rect_filled(
                r,
                radius + grow * 0.60,
                Color32::from_rgba_unmultiplied(24, 22, 20, alpha),
            )
        })
        .collect()
}

/// 在 `Frame::show` 之前预留底层阴影槽位，杜绝后绘阴影将前景卡片染灰染黄。
#[inline]
pub fn reserve_card_shadow(painter: &egui::Painter) -> egui::layers::ShapeIdx {
    painter.add(egui::Shape::Noop)
}

/// 将柔和环境阴影回填至底层槽位（严格位于卡片底色之下）。
#[inline]
pub fn commit_card_shadow(
    painter: &egui::Painter,
    slot: egui::layers::ShapeIdx,
    rect: Rect,
    radius: f32,
) {
    painter.set(slot, egui::Shape::Vec(build_card_shadow_shapes(rect, radius)));
}

/// 将贴顶凹肩刘海态的 4 层柔和落影（顶边严格齐平）回填至底层阴影槽位。
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn commit_notch_shadow(
    painter: &egui::Painter,
    slot: egui::layers::ShapeIdx,
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    strength: f32,
) {
    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let shapes = crate::ui::notch_shape::notch_shadow_shapes(
        rect, flare, flare_h, radius, strength, ppp,
    );
    painter.set(slot, egui::Shape::Vec(shapes));
}

/// 绘制柔和多层悬浮阴影（调用方须在填充卡片底色前调用）。
pub fn soft_card_shadow(painter: &egui::Painter, rect: Rect, radius: f32) {
    painter.extend(build_card_shadow_shapes(rect, radius));
}

// ==================== 零拷贝内置与系统字体装载 ====================

const HARMONY_KEYS: [&str; 4] = [
    "harmony-light",
    "harmony-regular",
    "harmony-medium",
    "harmony-bold",
];

struct Face {
    path: PathBuf,
    index: u32,
}

fn find_face(cands: &[(&str, u32)], dirs: &[PathBuf]) -> Option<Face> {
    for (name, index) in cands {
        for d in dirs {
            let q = d.join(name);
            if q.is_file() {
                return Some(Face {
                    path: q,
                    index: *index,
                });
            }
        }
    }
    None
}

fn harmony_font_dirs(windir: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            dirs.push(exe_dir.join("assets").join("fonts"));
            dirs.push(exe_dir.join("fonts"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("assets").join("fonts"));
    }
    #[cfg(any(debug_assertions, test))]
    dirs.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("fonts"),
    );
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        dirs.push(
            PathBuf::from(local_app_data)
                .join("Microsoft")
                .join("Windows")
                .join("Fonts"),
        );
    }
    dirs.push(windir.join("Fonts"));
    dirs
}

#[cfg(windows)]
struct MappedFont {
    _file: std::fs::File,
    mmap: memmap2::Mmap,
}

fn font_static_bytes(path: &Path) -> Option<&'static [u8]> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x4)
            .open(path)
        {
            if let Ok(mmap) = unsafe { memmap2::Mmap::map(&file) } {
                let leaked = Box::leak(Box::new(MappedFont { _file: file, mmap }));
                return Some(&leaked.mmap);
            }
        }
    }
    Some(Box::leak(std::fs::read(path).ok()?.into_boxed_slice()))
}

fn build_fonts() -> FontDefinitions {
    let windir = PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()));
    let dirs = vec![windir.join("Fonts")];
    let harmony_dirs = harmony_font_dirs(&windir);

    // 首选随包分发（或用户系统安装）的 HarmonyOS Sans SC 四档真实字重（Light 300 / Regular 400 / Medium 500 / Bold 700）。
    let harmony = [
        find_face(
            &[
                ("HarmonyOS_Sans_SC_Light.ttf", 0),
                ("HarmonyOS_Sans_SC_Regular.ttf", 0),
            ],
            &harmony_dirs,
        ),
        find_face(&[("HarmonyOS_Sans_SC_Regular.ttf", 0)], &harmony_dirs),
        find_face(&[("HarmonyOS_Sans_SC_Medium.ttf", 0)], &harmony_dirs),
        find_face(&[("HarmonyOS_Sans_SC_Bold.ttf", 0)], &harmony_dirs),
    ];
    let harmony_tweak = FontTweak {
        scale: 1.0,
        y_offset_factor: 0.0,
        ..FontTweak::default()
    };

    let latin = [
        find_face(&[("segoeuil.ttf", 0), ("segoeui.ttf", 0)], &dirs),
        find_face(&[("segoeui.ttf", 0), ("SegUIVar.ttf", 0)], &dirs),
        find_face(&[("seguisb.ttf", 0), ("segoeuib.ttf", 0)], &dirs),
        find_face(&[("segoeuib.ttf", 0), ("seguisb.ttf", 0)], &dirs),
    ];
    // 系统回退中文采用微软雅黑正体/粗体，确保缺失字形或无 assets/fonts 时平滑退化。
    let cjk = [
        find_face(&[("msyhl.ttc", 1), ("msyhl.ttc", 0), ("msyh.ttc", 1), ("msyh.ttc", 0), ("Deng.ttf", 0)], &dirs),
        find_face(&[("msyh.ttc", 1), ("msyh.ttc", 0), ("Deng.ttf", 0)], &dirs),
        find_face(&[("msyh.ttc", 1), ("msyh.ttc", 0), ("Deng.ttf", 0)], &dirs),
        find_face(&[("msyhbd.ttc", 1), ("msyhbd.ttc", 0), ("Dengb.ttf", 0)], &dirs),
    ];
    let korean_reg = find_face(&[("malgun.ttf", 0)], &dirs);
    let korean_bold = find_face(&[("malgunbd.ttf", 0), ("malgun.ttf", 0)], &dirs);
    let symbols = find_face(&[("seguisym.ttf", 0)], &dirs);

    let mut fonts = FontDefinitions::default();
    let mut cache: Vec<(PathBuf, u32, String)> = Vec::new();
    let mut add = |fonts: &mut FontDefinitions,
                   face: &Option<Face>,
                   key: String,
                   tweak: FontTweak|
     -> Option<String> {
        let face = face.as_ref()?;
        if let Some((_, _, k)) = cache
            .iter()
            .find(|(p, i, _)| *p == face.path && *i == face.index)
        {
            return Some(k.clone());
        }
        // The text and UI faces of a collection share the same mapped bytes.
        let shared = cache
            .iter()
            .find(|(path, _, _)| *path == face.path)
            .and_then(|(_, _, key)| fonts.font_data.get(key));
        let mut d = match shared {
            Some(data) => data.as_ref().clone(),
            None => FontData::from_static(font_static_bytes(&face.path)?),
        };
        d.index = face.index;
        d.tweak = tweak;
        fonts.font_data.insert(key.clone(), Arc::new(d));
        cache.push((face.path.clone(), face.index, key.clone()));
        Some(key)
    };

    let builtin = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    // 统一四档字重族（dt-light / dt-regular / dt-medium / dt-bold）：
    // HarmonyOS Sans SC (300/400/500/700) -> Segoe UI -> 微软雅黑 -> Malgun Gothic -> 符号 -> builtin
    let dt_names = [
        DT_LIGHT_FAMILY,
        DT_REGULAR_FAMILY,
        DT_MEDIUM_FAMILY,
        DT_BOLD_FAMILY,
    ];
    let mut dt_lists: [Vec<String>; 4] = Default::default();
    for (idx, fam_name) in dt_names.iter().enumerate() {
        let mut list = Vec::new();
        if let Some(k) = add(&mut fonts, &harmony[idx], HARMONY_KEYS[idx].to_owned(), harmony_tweak) {
            list.push(k);
        }
        if let Some(k) = add(&mut fonts, &latin[idx], format!("dt-lat{idx}"), FontTweak::default()) {
            list.push(k);
        }
        if let Some(k) = add(&mut fonts, &cjk[idx], format!("dt-cjk{idx}"), FontTweak::default()) {
            list.push(k);
        }
        let kor_face = if idx >= 2 { &korean_bold } else { &korean_reg };
        if let Some(k) = add(&mut fonts, kor_face, format!("dt-kor{idx}"), FontTweak::default()) {
            list.push(k);
        }
        if let Some(k) = add(&mut fonts, &symbols, format!("dt-sym{idx}"), FontTweak::default()) {
            list.push(k);
        }
        list.extend(builtin.iter().cloned());
        dt_lists[idx] = list.clone();
        fonts
            .families
            .insert(FontFamily::Name((*fam_name).into()), list);
    }

    // Proportional 统一指向 dt-regular（彻底消除旧 `semibold/bold` 与 `paw-*` 双轨分叉）
    fonts.families.insert(FontFamily::Proportional, dt_lists[1].clone());

    // 升级全局 Code/Monospace 字体栈：优先 Cascadia Mono / Consolas + HarmonyOS Sans SC Regular 中文回退 + 微软雅黑兜底
    let mono_latin = find_face(
        &[("CascadiaMono.ttf", 0), ("CascadiaCode.ttf", 0), ("consola.ttf", 0)],
        &dirs,
    );
    let mono_cjk = find_face(&[("msyh.ttc", 1), ("msyh.ttc", 0), ("Deng.ttf", 0)], &dirs);
    let builtin_mono = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let mut mono_list = Vec::new();
    if let Some(k) = add(&mut fonts, &mono_latin, "mono-latin".to_owned(), FontTweak::default()) {
        mono_list.push(k);
    }
    if let Some(k) = add(&mut fonts, &harmony[1], HARMONY_KEYS[1].to_owned(), harmony_tweak) {
        mono_list.push(k);
    }
    if let Some(k) = add(&mut fonts, &mono_cjk, "mono-cjk".to_owned(), FontTweak::default()) {
        mono_list.push(k);
    }
    if let Some(k) = add(&mut fonts, &symbols, "mono-sym".to_owned(), FontTweak::default()) {
        mono_list.push(k);
    }
    mono_list.extend(builtin_mono);
    fonts.families.insert(FontFamily::Monospace, mono_list);

    fonts
}

pub fn install_fonts_and_theme(ctx: &egui::Context) {
    static FONTS: OnceLock<FontDefinitions> = OnceLock::new();
    ctx.set_fonts(FONTS.get_or_init(build_fonts).clone());
    let mut style = (*ctx.style()).clone();
    style.visuals = cream_visuals();
    apply_base_text_styles(&mut style, 1.0);
    ctx.set_style(style);

    ctx.tessellation_options_mut(|opts| {
        opts.feathering = true;
        opts.feathering_size_in_pixels = 1.25;
        opts.round_line_segments_to_pixels = false;
    });

    // Keep egui's orange alignment diagnostics off the desktop UI in local builds.
    #[cfg(debug_assertions)]
    ctx.all_styles_mut(|style| style.debug.show_unaligned = false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_fonts_loads_harmony_weights_with_distinct_medium_and_bold() {
        let fonts_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("fonts");
        if !fonts_dir.join("HarmonyOS_Sans_SC_Regular.ttf").is_file() {
            return;
        }

        let defs = build_fonts();

        for key in HARMONY_KEYS {
            let data = defs
                .font_data
                .get(key)
                .unwrap_or_else(|| panic!("expected font data key `{key}` to be registered"));
            assert!(
                (data.tweak.y_offset_factor - 0.0).abs() < f32::EPSILON,
                "expected neutral baseline y_offset_factor for `{key}`"
            );
            assert!(
                (data.tweak.scale - 1.0).abs() < f32::EPSILON,
                "expected neutral scale for `{key}`"
            );
        }

        let proportional = defs
            .families
            .get(&FontFamily::Proportional)
            .expect("Proportional family");
        let dt_light = defs
            .families
            .get(&FontFamily::Name(DT_LIGHT_FAMILY.into()))
            .expect("dt-light family");
        let dt_regular = defs
            .families
            .get(&FontFamily::Name(DT_REGULAR_FAMILY.into()))
            .expect("dt-regular family");
        let dt_medium = defs
            .families
            .get(&FontFamily::Name(DT_MEDIUM_FAMILY.into()))
            .expect("dt-medium family");
        let dt_bold = defs
            .families
            .get(&FontFamily::Name(DT_BOLD_FAMILY.into()))
            .expect("dt-bold family");

        assert_eq!(proportional.first().map(String::as_str), Some(HARMONY_KEYS[1]));
        if fonts_dir.join("HarmonyOS_Sans_SC_Light.ttf").is_file() {
            assert_eq!(dt_light.first().map(String::as_str), Some(HARMONY_KEYS[0]));
            assert_ne!(dt_light.first(), dt_regular.first());
        }
        assert_eq!(dt_regular.first().map(String::as_str), Some(HARMONY_KEYS[1]));
        assert_eq!(dt_medium.first().map(String::as_str), Some(HARMONY_KEYS[2]));
        assert_eq!(dt_bold.first().map(String::as_str), Some(HARMONY_KEYS[3]));
        assert_ne!(dt_medium.first(), dt_bold.first());

        let mono = defs
            .families
            .get(&FontFamily::Monospace)
            .expect("Monospace family");
        let harmony_pos = mono
            .iter()
            .position(|k| k == HARMONY_KEYS[1])
            .expect("Monospace should include HarmonyOS Regular CJK fallback");
        if defs.font_data.contains_key("mono-latin") {
            assert!(
                harmony_pos > 0,
                "Monospace should keep monospace Latin face before HarmonyOS CJK fallback"
            );
        }
        if let Some(cjk_pos) = mono
            .iter()
            .position(|k| k == "mono-cjk" || k == "dt-cjk1")
        {
            assert!(
                harmony_pos < cjk_pos,
                "HarmonyOS Regular should precede msyh fallback in Monospace"
            );
        }
    }
}
