//! Windows 10/11 原生离线 OCR 引擎（`Windows.Media.Ocr`）：零模型体积膨胀、纯本地 `<40ms` 识别。
//!
//! 针对原生 WinRT OCR 的三项体验增强：
//! 1. **小尺寸截图自动补边与 `2×` 超分**：紧贴边缘裁出的单行按钮/小字自动补 `16px` 边缘延拓留白并按需放大，识别后坐标精准反算回原图；
//! 2. **中英混排优先语言选择**：当系统装有中文识别包时优先挂载 `zh-Hans*`（原生同时支持中文+英文+数字），避免英文系统界面下漏识汉字；
//! 3. **中文逐字空格智能消除**：按 `OcrWord` 重组行文本，自动剔除 WinRT 在相邻汉字间插入的多余空格，同时保留英文单词间距。

use image::{Rgba, RgbaImage};

/// 单行 OCR 识别结果（坐标相对于选区左上角物理像素）。
#[derive(Clone, Debug, PartialEq)]
pub struct OcrLineBlock {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// 聚类后的自然段落块（供原位屏幕翻译按段连贯翻译与叠层排版）。
#[derive(Clone, Debug, PartialEq)]
pub struct OcrParagraphBlock {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// 完整选区 OCR 输出。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OcrResultData {
    pub full_text: String,
    pub lines: Vec<OcrLineBlock>,
    pub paragraphs: Vec<OcrParagraphBlock>,
}

/// 判断字符是否属于无需空格分隔的东亚宽字符（汉字、假名、全角标点）。
pub fn is_cjk_no_space_char(c: char) -> bool {
    let u = c as u32;
    (0x2E80..=0x9FFF).contains(&u)
        || (0x3000..=0x30FF).contains(&u)
        || (0x3400..=0x4DBF).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || (0xFF00..=0xFF60).contains(&u)
}

/// 判断字符是否属于全角标点符号（与中英文相邻均不插入额外空格）。
fn is_fullwidth_punct(c: char) -> bool {
    let u = c as u32;
    (0x3000..=0x303F).contains(&u)
        || (0xFF00..=0xFF60).contains(&u)
        || matches!(c, '—' | '…' | '·' | '“' | '”' | '‘' | '’')
}

/// 智能拼接同一行内的 `OcrWord` 切片：相邻汉字之间及全角标点两侧不加空格，中英边界与西文单词之间保留单空格。
pub fn join_ocr_words_smart<S: AsRef<str>>(words: &[S]) -> String {
    let mut out = String::new();
    for raw in words {
        let piece = raw.as_ref().trim();
        if piece.is_empty() {
            continue;
        }
        if let (Some(prev), Some(next)) = (out.chars().last(), piece.chars().next()) {
            let omit_space = (is_cjk_no_space_char(prev) && is_cjk_no_space_char(next))
                || is_fullwidth_punct(prev)
                || is_fullwidth_punct(next);
            if !omit_space && !prev.is_whitespace() {
                out.push(' ');
            }
        }
        out.push_str(piece);
    }
    out
}

/// 将离散的 OCR 文本行按几何邻近度与对齐关系聚类为连贯自然段落（对齐 ZTools 段落合并策略）。
pub fn cluster_lines_into_paragraphs(lines: &[OcrLineBlock]) -> Vec<OcrParagraphBlock> {
    if lines.is_empty() {
        return Vec::new();
    }
    let mut sorted = lines.to_vec();
    sorted.sort_by(|a, b| {
        a.top
            .partial_cmp(&b.top)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                a.left
                    .partial_cmp(&b.left)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    let mut paras: Vec<OcrParagraphBlock> = Vec::new();
    for line in sorted {
        let text = line.text.trim();
        if text.is_empty() {
            continue;
        }
        let line_h = (line.bottom - line.top).max(8.0);
        let mut merged = false;

        if let Some(last) = paras.last_mut() {
            let last_w = (last.right - last.left).max(1.0);
            let line_w = (line.right - line.left).max(1.0);
            let v_gap = line.top - last.bottom;
            let overlap_w = (last.right.min(line.right) - last.left.max(line.left)).max(0.0);
            let left_diff = (line.left - last.left).abs();

            let vertically_close = v_gap >= -line_h * 0.45 && v_gap <= line_h * 0.88;
            let horizontally_aligned =
                overlap_w >= last_w.min(line_w) * 0.25 || left_diff <= line_h * 2.2;

            if vertically_close && horizontally_aligned {
                let join_with_space = match (last.text.chars().last(), text.chars().next()) {
                    (Some(p), Some(n)) => !(is_cjk_no_space_char(p) || is_cjk_no_space_char(n)),
                    _ => false,
                };
                if last.text.ends_with('-') && last.text.len() > 1 {
                    last.text.pop();
                    last.text.push_str(text);
                } else {
                    if join_with_space {
                        last.text.push(' ');
                    }
                    last.text.push_str(text);
                }
                last.left = last.left.min(line.left);
                last.top = last.top.min(line.top);
                last.right = last.right.max(line.right);
                last.bottom = last.bottom.max(line.bottom);
                merged = true;
            }
        }

        if !merged {
            paras.push(OcrParagraphBlock {
                text: text.to_string(),
                left: line.left,
                top: line.top,
                right: line.right,
                bottom: line.bottom,
            });
        }
    }
    paras
}

/// 为极小选区自动做 `2×` 双线性放大与 `16px` 边缘颜色延拓留白，返回 `(处理后图像, 缩放倍率, 留白像素)`。
fn prepare_image_for_ocr(src: &RgbaImage) -> (RgbaImage, f32, u32) {
    let (w, h) = src.dimensions();
    let scale = if w < 140 || h < 52 { 2u32 } else { 1u32 };
    let upscaled = if scale > 1 {
        image::imageops::resize(
            src,
            w.saturating_mul(scale).max(1),
            h.saturating_mul(scale).max(1),
            image::imageops::FilterType::Triangle,
        )
    } else {
        src.clone()
    };

    let pad = 16u32;
    let uw = upscaled.width();
    let uh = upscaled.height();
    let pw = uw + pad * 2;
    let ph = uh + pad * 2;
    let mut padded = RgbaImage::from_pixel(pw, ph, Rgba([255, 255, 255, 255]));
    for py in 0..ph {
        let sy = py.saturating_sub(pad).min(uh.saturating_sub(1));
        for px in 0..pw {
            let sx = px.saturating_sub(pad).min(uw.saturating_sub(1));
            padded.put_pixel(px, py, *upscaled.get_pixel(sx, sy));
        }
    }
    (padded, scale as f32, pad)
}

/// 在当前（建议后台 MTA）线程同步执行一次 Windows 原生离线 OCR 识别。
#[cfg(windows)]
pub fn recognize_rgba_offline(image: &RgbaImage) -> Result<OcrResultData, String> {
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    let (orig_w, orig_h) = image.dimensions();
    if orig_w < 2 || orig_h < 2 {
        return Err("选区过小，无法识别文字".into());
    }

    let (prepared, scale, pad) = prepare_image_for_ocr(image);
    let pw = prepared.width();
    let ph = prepared.height();
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096);
    let (work_img, extra_downscale) = if pw > max_dim || ph > max_dim {
        let ratio = (max_dim as f32 / pw.max(ph) as f32).clamp(0.1, 1.0);
        let nw = ((pw as f32 * ratio).round() as u32).max(2);
        let nh = ((ph as f32 * ratio).round() as u32).max(2);
        (
            image::imageops::resize(&prepared, nw, nh, image::imageops::FilterType::Triangle),
            ratio,
        )
    } else {
        (prepared, 1.0f32)
    };

    let ww = work_img.width();
    let wh = work_img.height();
    let mut bgra = Vec::with_capacity((ww as usize) * (wh as usize) * 4);
    for px in work_img.pixels() {
        bgra.extend_from_slice(&[px.0[2], px.0[1], px.0[0], 255]);
    }

    unsafe {
        let com_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = com_hr.is_ok();

        let res = (|| -> Result<OcrResultData, String> {
            let engine = select_best_ocr_engine()
                .ok_or_else(|| "未找到可用的 Windows 离线 OCR 语言包，请在系统语言设置中安装光学字符识别组件".to_string())?;

            let writer = DataWriter::new().map_err(|e| format!("初始化图像缓冲失败：{e}"))?;
            writer
                .WriteBytes(&bgra)
                .map_err(|e| format!("写入图像字节失败：{e}"))?;
            let buffer = writer
                .DetachBuffer()
                .map_err(|e| format!("提取图像缓冲失败：{e}"))?;
            let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
                &buffer,
                BitmapPixelFormat::Bgra8,
                ww as i32,
                wh as i32,
            )
            .map_err(|e| format!("构造 SoftwareBitmap 失败：{e}"))?;

            let ocr_res = engine
                .RecognizeAsync(&bitmap)
                .map_err(|e| format!("启动 OCR 识别失败：{e}"))?
                .get()
                .map_err(|e| format!("OCR 识别执行失败：{e}"))?;

            let raw_lines = ocr_res
                .Lines()
                .map_err(|e| format!("读取识别结果行失败：{e}"))?;
            let line_count = raw_lines.Size().unwrap_or(0);

            let mut lines = Vec::with_capacity(line_count as usize);
            for i in 0..line_count {
                let Ok(line) = raw_lines.GetAt(i) else {
                    continue;
                };
                let Ok(words) = line.Words() else {
                    continue;
                };
                let w_cnt = words.Size().unwrap_or(0);
                let mut word_strs = Vec::with_capacity(w_cnt as usize);
                let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
                let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);

                for j in 0..w_cnt {
                    if let Ok(word) = words.GetAt(j) {
                        if let Ok(t) = word.Text() {
                            let s = t.to_string();
                            if !s.trim().is_empty() {
                                word_strs.push(s);
                            }
                        }
                        if let Ok(rc) = word.BoundingRect() {
                            // 逆映射：(work_coord / extra_downscale - pad) / scale
                            let lx = ((rc.X / extra_downscale) - pad as f32) / scale;
                            let ty = ((rc.Y / extra_downscale) - pad as f32) / scale;
                            let rx = (((rc.X + rc.Width) / extra_downscale) - pad as f32) / scale;
                            let by = (((rc.Y + rc.Height) / extra_downscale) - pad as f32) / scale;
                            min_x = min_x.min(lx);
                            min_y = min_y.min(ty);
                            max_x = max_x.max(rx);
                            max_y = max_y.max(by);
                        }
                    }
                }

                let joined = if !word_strs.is_empty() {
                    join_ocr_words_smart(&word_strs)
                } else {
                    line.Text().map(|h| h.to_string()).unwrap_or_default()
                };
                let trimmed = joined.trim();
                if trimmed.is_empty() {
                    continue;
                }

                let ow = orig_w as f32;
                let oh = orig_h as f32;
                let left = if min_x.is_finite() {
                    min_x.clamp(0.0, ow)
                } else {
                    0.0
                };
                let top = if min_y.is_finite() {
                    min_y.clamp(0.0, oh)
                } else {
                    0.0
                };
                let right = if max_x.is_finite() {
                    max_x.clamp(left + 1.0, ow)
                } else {
                    ow
                };
                let bottom = if max_y.is_finite() {
                    max_y.clamp(top + 1.0, oh)
                } else {
                    oh
                };

                lines.push(OcrLineBlock {
                    text: trimmed.to_string(),
                    left,
                    top,
                    right,
                    bottom,
                });
            }

            let paragraphs = cluster_lines_into_paragraphs(&lines);
            let full_text = lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");

            let _ = Language::CreateLanguage;
            Ok(OcrResultData {
                full_text,
                lines,
                paragraphs,
            })
        })();

        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

#[cfg(windows)]
fn select_best_ocr_engine() -> Option<windows::Media::Ocr::OcrEngine> {
    use windows::Media::Ocr::OcrEngine;

    // 优先检查本机已安装的识别语言列表：若装有简体/繁体中文包，其自带完整中英双语混排能力
    if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
        let count = langs.Size().unwrap_or(0);
        let mut preferred_zh = None;
        let mut first_any = None;
        for i in 0..count {
            if let Ok(lang) = langs.GetAt(i) {
                if first_any.is_none() {
                    first_any = Some(lang.clone());
                }
                if let Ok(tag) = lang.LanguageTag() {
                    let lower = tag.to_string().to_ascii_lowercase();
                    if lower.starts_with("zh-hans") || lower == "zh-cn" {
                        preferred_zh = Some(lang);
                        break;
                    }
                    if preferred_zh.is_none() && lower.starts_with("zh") {
                        preferred_zh = Some(lang);
                    }
                }
            }
        }
        if let Some(zh) = preferred_zh {
            if let Ok(eng) = OcrEngine::TryCreateFromLanguage(&zh) {
                return Some(eng);
            }
        }
        if let Ok(eng) = OcrEngine::TryCreateFromUserProfileLanguages() {
            return Some(eng);
        }
        if let Some(any) = first_any {
            if let Ok(eng) = OcrEngine::TryCreateFromLanguage(&any) {
                return Some(eng);
            }
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages().ok()
}

#[cfg(not(windows))]
pub fn recognize_rgba_offline(_image: &RgbaImage) -> Result<OcrResultData, String> {
    Err("当前平台暂未启用 Windows.Media.Ocr".into())
}
