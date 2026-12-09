//! 一键生成「今日进宝陪班手账卡」：纯 Rust 奶油风高分 PNG 软件排版渲染 + 自动写入系统图片剪贴板。

use crate::config::{config_dir, AssetPaths, DailyState, Settings};
use crate::shell::resources::SHARE_CARD;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use chrono::Local;
use image::{imageops::FilterType, Rgba, RgbaImage};
use std::path::PathBuf;
use std::sync::{mpsc, OnceLock};

pub const CARD_W: u32 = 720;
pub const CARD_H: u32 = 940;

#[derive(Clone, Debug)]
pub struct GeneratedCard {
    pub path: PathBuf,
    pub copied_to_clipboard: bool,
}

/// 在单槽位后台线程 `SHARE_CARD` 异步渲染、落盘并复制手账卡，绝不阻塞主界面动画帧。
pub fn spawn_share_card_job(
    settings: Settings,
    daily: DailyState,
    assets: Option<AssetPaths>,
    fallback_cat_rgba: Vec<u8>,
    on_done: impl FnOnce() + Send + 'static,
) -> Option<mpsc::Receiver<Result<GeneratedCard, String>>> {
    let (tx, rx) = mpsc::channel();
    SHARE_CARD.spawn(move || {
        let res = generate_daily_companion_card(
            &settings,
            &daily,
            assets.as_ref(),
            &fallback_cat_rgba,
        );
        let _ = tx.send(res);
        on_done();
    })?;
    Some(rx)
}

fn sanitize_filename_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control()
            || matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            continue;
        }
        out.push(ch);
    }
    let trimmed = out
        .trim()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if trimmed.is_empty() {
        "小兜".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 生成今日陪班手账卡 PNG，并自动复制图片到 Windows 剪贴板（可直接 Ctrl+V 发微信/小红书）。
pub fn generate_daily_companion_card(
    settings: &Settings,
    daily: &DailyState,
    assets: Option<&AssetPaths>,
    fallback_cat_rgba: &[u8],
) -> Result<GeneratedCard, String> {
    let img = render_companion_card_rgba(settings, daily, assets, fallback_cat_rgba)?;
    let cards_dir = config_dir().join("cards");
    std::fs::create_dir_all(&cards_dir).map_err(|e| format!("创建手账目录失败：{e}"))?;

    let date_tag = Local::now().format("%Y-%m-%d").to_string();
    let safe_name = sanitize_filename_component(&settings.profile.name);
    let file_name = format!("{safe_name}陪班手账-{date_tag}.png");
    let out_path = cards_dir.join(file_name);
    img.save(&out_path)
        .map_err(|e| format!("保存陪班手账 PNG 失败：{e}"))?;

    let copied = copy_rgba_to_windows_clipboard(&img);
    Ok(GeneratedCard {
        path: out_path,
        copied_to_clipboard: copied,
    })
}

pub fn render_companion_card_rgba(
    settings: &Settings,
    daily: &DailyState,
    assets: Option<&AssetPaths>,
    fallback_cat_rgba: &[u8],
) -> Result<RgbaImage, String> {
    let mut canvas = RgbaImage::new(CARD_W, CARD_H);

    // 1. 柔和燕麦奶油渐变底色
    for y in 0..CARD_H {
        let t = y as f32 / CARD_H as f32;
        let r = (250.0 * (1.0 - t) + 241.0 * t) as u8;
        let g = (245.0 * (1.0 - t) + 233.0 * t) as u8;
        let b = (237.0 * (1.0 - t) + 221.0 * t) as u8;
        for x in 0..CARD_W {
            canvas.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }

    // 2. 主手账内页白卡 + 柔和边框
    fill_round_rect(
        &mut canvas,
        36,
        36,
        CARD_W as i32 - 72,
        CARD_H as i32 - 72,
        28,
        [255, 253, 249, 255],
    );
    stroke_round_rect(
        &mut canvas,
        36,
        36,
        CARD_W as i32 - 72,
        CARD_H as i32 - 72,
        28,
        2,
        [232, 219, 205, 255],
    );

    // 顶部焦糖色丝带条与角落猫爪印章
    fill_round_rect(&mut canvas, 72, 68, 96, 8, 4, [200, 138, 86, 255]);
    draw_paw_stamp(&mut canvas, 616, 88, 1.35, [200, 138, 86, 70]);

    // 3. 中心暖色圆形光晕 + 进宝高清写真肖像
    fill_circle(&mut canvas, (CARD_W / 2) as i32, 286, 118, [246, 238, 227, 255]);
    fill_circle(&mut canvas, (CARD_W / 2) as i32, 286, 102, [252, 247, 240, 255]);

    let portrait = load_portrait_image(assets, fallback_cat_rgba);
    if let Some(cat_img) = portrait {
        let resized = image::imageops::resize(&cat_img, 236, 236, FilterType::Lanczos3);
        composite_rgba(
            &mut canvas,
            &resized,
            (CARD_W as i32 - 236) / 2,
            286 - 122,
        );
    }

    // 4. 加载系统中文字体进行抗锯齿文字排版（若无系统字体仍优雅输出图案卡片）
    if let Some(font) = load_cjk_font() {
        let now = Local::now();
        let today_str = now.format("%Y.%m.%d").to_string();
        let name = &settings.profile.name;

        draw_text(
            &mut canvas,
            &font,
            72,
            90,
            34.0,
            [79, 64, 53, 255],
            &format!("{name} · 今日陪班手账"),
        );
        draw_text(
            &mut canvas,
            &font,
            72,
            134,
            19.0,
            [148, 131, 117, 255],
            &format!("{today_str}  |  {}", settings.profile.breed),
        );

        let home_days = settings
            .profile
            .days_at_home(now.date_naive())
            .unwrap_or_else(|| daily.companion_days.max(1) as i64);
        let pill_text = format!("到家陪伴第 {home_days} 天");
        fill_round_rect(&mut canvas, 258, 414, 204, 36, 18, [246, 234, 220, 255]);
        draw_text_centered(
            &mut canvas,
            &font,
            (CARD_W / 2) as i32,
            420,
            18.5,
            [184, 120, 68, 255],
            &pill_text,
        );

        // 四宫格今日陪伴数据便签
        let cards = [
            (
                72,
                474,
                "今日顺毛充电",
                format!("{} 次", daily.pet_strokes),
                [250, 243, 234, 255],
                [200, 138, 86, 255],
            ),
            (
                372,
                474,
                "猫窝番茄专注",
                format!("{} 分钟 ({}轮)", daily.focus_minutes, daily.focus_sessions),
                [238, 245, 239, 255],
                [108, 154, 123, 255],
            ),
            (
                72,
                596,
                "起身伸懒腰护腰",
                format!("{} 次", daily.stretch_breaks),
                [238, 245, 239, 255],
                [108, 154, 123, 255],
            ),
            (
                372,
                596,
                "今日水润打卡",
                format!(
                    "{}/{} 杯 ({}ml)",
                    daily.water_cups,
                    settings.water_goal_cups,
                    daily.water_cups * settings.water_cup_ml
                ),
                [235, 244, 252, 255],
                [76, 134, 186, 255],
            ),
        ];

        for (bx, by, label, val, bg, accent) in cards {
            fill_round_rect(&mut canvas, bx, by, 276, 104, 18, bg);
            draw_text(&mut canvas, &font, bx + 22, by + 18, 17.5, [138, 122, 109, 255], label);
            draw_text(&mut canvas, &font, bx + 22, by + 50, 27.0, accent, &val);
        }

        // 饮水进度条
        fill_round_rect(&mut canvas, 72, 722, 576, 16, 8, [235, 244, 252, 255]);
        let ratio = (daily.water_cups as f32 / settings.water_goal_cups.max(1) as f32).clamp(0.0, 1.0);
        let fill_w = ((576.0 * ratio).round() as i32).max(if daily.water_cups > 0 { 20 } else { 0 });
        if fill_w > 0 {
            fill_round_rect(&mut canvas, 72, 722, fill_w, 16, 8, [76, 134, 186, 255]);
        }

        // 进宝今日悄悄话寄语栏
        fill_round_rect(&mut canvas, 72, 760, 576, 108, 18, [249, 244, 237, 255]);
        let quote = build_daily_quote(name, daily, settings.water_goal_cups);
        draw_text(
            &mut canvas,
            &font,
            96,
            778,
            18.5,
            [184, 120, 68, 255],
            &format!("{name} 的今日寄语："),
        );
        draw_text(&mut canvas, &font, 96, 814, 18.0, [89, 73, 61, 255], &quote);
        draw_text_centered(
            &mut canvas,
            &font,
            (CARD_W / 2) as i32,
            876,
            14.5,
            [172, 155, 141, 255],
            "小兜 · Pawkit · 真宠桌面陪伴与轻提醒小助手",
        );
    }

    Ok(canvas)
}

fn build_daily_quote(name: &str, daily: &DailyState, water_goal: u32) -> String {
    if daily.focus_minutes >= 45 {
        format!("今天专心忙了好久呀，下班早点回家抱真{name}充充电！")
    } else if daily.water_cups >= water_goal {
        format!("今天喝水超标完成！{name} 给你颁一枚水润铲屎官小红花~")
    } else if daily.pet_strokes >= 10 {
        format!("今天被你顺毛 {} 次，{name} 在工位桌角呼噜了一整天~", daily.pet_strokes)
    } else {
        format!("有 {name} 在电脑桌角乖乖守着，今天也是被毛茸茸治愈的一天~")
    }
}

fn load_portrait_image(assets: Option<&AssetPaths>, fallback_rgba: &[u8]) -> Option<RgbaImage> {
    if let Some(paths) = assets {
        for cand in ["frontsit.png", "play.png", "crouch.png"] {
            let p = paths.keys_dir.join(cand);
            if let Ok(img) = image::open(&p) {
                return Some(img.to_rgba8());
            }
        }
    }
    if fallback_rgba.len() == 256 * 256 * 4 {
        return RgbaImage::from_raw(256, 256, fallback_rgba.to_vec());
    }
    None
}

fn load_cjk_font() -> Option<FontArc> {
    static CJK_FONT: OnceLock<Option<FontArc>> = OnceLock::new();
    CJK_FONT
        .get_or_init(|| {
            let candidates = [
                r"C:\Windows\Fonts\msyh.ttc",
                r"C:\Windows\Fonts\msyhbd.ttc",
                r"C:\Windows\Fonts\simhei.ttf",
            ];
            for p in candidates {
                if let Ok(bytes) = std::fs::read(p) {
                    if let Ok(f) = FontArc::try_from_vec(bytes) {
                        return Some(f);
                    }
                }
            }
            None
        })
        .clone()
}

fn draw_text(
    img: &mut RgbaImage,
    font: &FontArc,
    x: i32,
    y: i32,
    px: f32,
    color: [u8; 4],
    text: &str,
) {
    let scaled = font.as_scaled(PxScale::from(px));
    let mut pen_x = x as f32;
    let baseline_y = y as f32 + scaled.ascent();
    let mut prev_gid = None;

    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(prev) = prev_gid {
            pen_x += scaled.kern(prev, gid);
        }
        let glyph = gid.with_scale_and_position(PxScale::from(px), ab_glyph::point(pen_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px_x = bounds.min.x as i32 + gx as i32;
                let px_y = bounds.min.y as i32 + gy as i32;
                let alpha = (cov * (color[3] as f32 / 255.0) * 255.0).round() as u8;
                blend_px(img, px_x, px_y, [color[0], color[1], color[2], alpha]);
            });
        }
        pen_x += scaled.h_advance(gid);
        prev_gid = Some(gid);
    }
}

fn draw_text_centered(
    img: &mut RgbaImage,
    font: &FontArc,
    center_x: i32,
    y: i32,
    px: f32,
    color: [u8; 4],
    text: &str,
) {
    let scaled = font.as_scaled(PxScale::from(px));
    let mut width = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, gid);
        }
        width += scaled.h_advance(gid);
        prev = Some(gid);
    }
    draw_text(img, font, center_x - (width * 0.5) as i32, y, px, color, text);
}

fn fill_round_rect(img: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, r: i32, c: [u8; 4]) {
    let r_f = r as f32;
    for py in y..(y + h) {
        for px in x..(x + w) {
            let dx = if px < x + r {
                (x + r - px) as f32
            } else if px >= x + w - r {
                (px - (x + w - r - 1)) as f32
            } else {
                0.0
            };
            let dy = if py < y + r {
                (y + r - py) as f32
            } else if py >= y + h - r {
                (py - (y + h - r - 1)) as f32
            } else {
                0.0
            };
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= r_f + 0.6 {
                let cov = (r_f + 0.6 - dist).clamp(0.0, 1.0);
                let a = (c[3] as f32 * cov) as u8;
                blend_px(img, px, py, [c[0], c[1], c[2], a]);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_round_rect(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    r: i32,
    thickness: i32,
    c: [u8; 4],
) {
    let r_f = r as f32;
    let inner_r = (r - thickness).max(0) as f32;
    for py in y..(y + h) {
        for px in x..(x + w) {
            let in_inner_x = px >= x + thickness && px < x + w - thickness;
            let in_inner_y = py >= y + thickness && py < y + h - thickness;
            if in_inner_x && in_inner_y {
                let ix = x + thickness;
                let iy = y + thickness;
                let iw = w - thickness * 2;
                let ih = h - thickness * 2;
                let idx = if px < ix + (r - thickness) {
                    (ix + (r - thickness) - px) as f32
                } else if px >= ix + iw - (r - thickness) {
                    (px - (ix + iw - (r - thickness) - 1)) as f32
                } else {
                    0.0
                };
                let idy = if py < iy + (r - thickness) {
                    (iy + (r - thickness) - py) as f32
                } else if py >= iy + ih - (r - thickness) {
                    (py - (iy + ih - (r - thickness) - 1)) as f32
                } else {
                    0.0
                };
                if (idx * idx + idy * idy).sqrt() <= inner_r - 0.5 {
                    continue;
                }
            }
            let dx = if px < x + r {
                (x + r - px) as f32
            } else if px >= x + w - r {
                (px - (x + w - r - 1)) as f32
            } else {
                0.0
            };
            let dy = if py < y + r {
                (y + r - py) as f32
            } else if py >= y + h - r {
                (py - (y + h - r - 1)) as f32
            } else {
                0.0
            };
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= r_f + 0.5 {
                blend_px(img, px, py, c);
            }
        }
    }
}

fn fill_circle(img: &mut RgbaImage, cx: i32, cy: i32, r: i32, c: [u8; 4]) {
    let rf = r as f32;
    for py in (cy - r - 1)..=(cy + r + 1) {
        for px in (cx - r - 1)..=(cx + r + 1) {
            let d = (((px - cx) * (px - cx) + (py - cy) * (py - cy)) as f32).sqrt();
            if d <= rf + 0.6 {
                let cov = (rf + 0.6 - d).clamp(0.0, 1.0);
                blend_px(img, px, py, [c[0], c[1], c[2], (c[3] as f32 * cov) as u8]);
            }
        }
    }
}

fn draw_paw_stamp(img: &mut RgbaImage, cx: i32, cy: i32, s: f32, c: [u8; 4]) {
    fill_circle(img, cx, cy + (5.0 * s) as i32, (10.0 * s) as i32, c);
    for (ox, oy) in [(-11.0, -7.0), (-4.0, -13.0), (4.0, -13.0), (11.0, -7.0)] {
        fill_circle(
            img,
            cx + (ox * s) as i32,
            cy + (oy * s) as i32,
            (4.8 * s) as i32,
            c,
        );
    }
}

fn composite_rgba(dst: &mut RgbaImage, src: &RgbaImage, ox: i32, oy: i32) {
    for sy in 0..src.height() {
        for sx in 0..src.width() {
            let p = src.get_pixel(sx, sy).0;
            if p[3] > 0 {
                blend_px(dst, ox + sx as i32, oy + sy as i32, p);
            }
        }
    }
}

fn blend_px(img: &mut RgbaImage, x: i32, y: i32, src: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 || src[3] == 0 {
        return;
    }
    let dst = img.get_pixel_mut(x as u32, y as u32);
    let sa = src[3] as f32 / 255.0;
    let inv = 1.0 - sa;
    dst.0[0] = (src[0] as f32 * sa + dst.0[0] as f32 * inv).round() as u8;
    dst.0[1] = (src[1] as f32 * sa + dst.0[1] as f32 * inv).round() as u8;
    dst.0[2] = (src[2] as f32 * sa + dst.0[2] as f32 * inv).round() as u8;
    dst.0[3] = 255;
}

/// 将生成的 RGBA 手账图以标准 32-bit `CF_DIB` 写入 Windows 剪贴板（标记为不进文本历史）。
#[cfg(windows)]
fn copy_rgba_to_windows_clipboard(img: &RgbaImage) -> bool {
    use windows::Win32::System::DataExchange::OpenClipboard;

    unsafe {
        if OpenClipboard(None).is_err() {
            // 避免在 UI 线程阻塞 sleep：若剪贴板正被其他应用短暂占用，转交短生命周期后台线程重试写入。
            let cloned = img.clone();
            let _ = std::thread::Builder::new()
                .name("pawkit-card-clip".into())
                .spawn(move || {
                    for _ in 0..5 {
                        std::thread::sleep(std::time::Duration::from_millis(15));
                        if copy_rgba_to_windows_clipboard_once(&cloned) {
                            break;
                        }
                    }
                });
            return true;
        }
        write_rgba_to_opened_clipboard(img)
    }
}

#[cfg(windows)]
fn copy_rgba_to_windows_clipboard_once(img: &RgbaImage) -> bool {
    use windows::Win32::System::DataExchange::OpenClipboard;
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        write_rgba_to_opened_clipboard(img)
    }
}

#[cfg(windows)]
unsafe fn write_rgba_to_opened_clipboard(img: &RgbaImage) -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
    };

    const CF_DIB_ID: u32 = 8;
    let w = img.width() as usize;
    let h = img.height() as usize;
    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let pixels_size = w * h * 4;
    let total_size = header_size + pixels_size;

    {
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, total_size) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            let _ = CloseClipboard();
            return false;
        }

        let bih = BITMAPINFOHEADER {
            biSize: header_size as u32,
            biWidth: w as i32,
            biHeight: h as i32, // bottom-up DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: pixels_size as u32,
            ..Default::default()
        };
        std::ptr::copy_nonoverlapping(
            &bih as *const BITMAPINFOHEADER as *const u8,
            ptr,
            header_size,
        );

        let dst_px = ptr.add(header_size);
        for y in 0..h {
            let src_y = h - 1 - y; // DIB 自底向上存储
            for x in 0..w {
                let p = img.get_pixel(x as u32, src_y as u32).0;
                let off = (y * w + x) * 4;
                *dst_px.add(off) = p[2];     // B
                *dst_px.add(off + 1) = p[1]; // G
                *dst_px.add(off + 2) = p[0]; // R
                *dst_px.add(off + 3) = p[3]; // A
            }
        }
        let _ = GlobalUnlock(hmem);
        let ok = match SetClipboardData(CF_DIB_ID, HANDLE(hmem.0)) {
            Ok(_) => true,
            Err(_) => {
                let _ = GlobalFree(hmem);
                false
            }
        };
        for fmt_name in [
            w!("Peeko.ClipboardHistoryCopy"),
            w!("ExcludeClipboardContentFromMonitorProcessing"),
        ] {
            let fmt = RegisterClipboardFormatW(fmt_name);
            if fmt != 0 {
                if let Ok(flag_mem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4) {
                    if SetClipboardData(fmt, HANDLE(flag_mem.0)).is_err() {
                        let _ = GlobalFree(flag_mem);
                    }
                }
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(not(windows))]
fn copy_rgba_to_windows_clipboard(_img: &RgbaImage) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_card_renders_crisp_high_dpi_canvas() {
        let settings = Settings::default();
        let daily = DailyState {
            water_cups: 5,
            pet_strokes: 28,
            focus_minutes: 50,
            focus_sessions: 2,
            stretch_breaks: 3,
            ..DailyState::default()
        };
        let dummy = vec![0u8; 256 * 256 * 4];
        let img = render_companion_card_rgba(&settings, &daily, None, &dummy).unwrap();
        assert_eq!(img.dimensions(), (CARD_W, CARD_H));
    }

    #[test]
    fn sanitize_filename_component_strips_windows_invalid_chars_and_falls_back() {
        assert_eq!(sanitize_filename_component("进宝"), "进宝");
        assert_eq!(
            sanitize_filename_component("小兜/猫:名*测试?\"<>|\r\n\t...  "),
            "小兜猫名测试"
        );
        assert_eq!(sanitize_filename_component("   ...   "), "小兜");
        assert_eq!(sanitize_filename_component(r#"\/:*?"<>|"#), "小兜");
        assert_eq!(sanitize_filename_component("  米粒 . ."), "米粒");
    }
}
