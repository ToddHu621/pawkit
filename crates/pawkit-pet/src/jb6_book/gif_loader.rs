//! 自定义 `.gif` 原生解码、缩放、白底泛洪抠图、二值透明羽化与角色栖息扩展扫描。

use super::frame_types::{resolve_key_image_path, ClipData, FrameSource, FRAME_BYTES, FRAME_SIZE};
use super::Jb6Atlas;
use crate::landmarks::LandmarkBook;
use crate::window_perch::{CLIMB_CLIP, CLIMB_FRAMES, CLIP, FRAME_COUNT};
use pawkit_core::AssetPaths;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAX_CUSTOM_GIF_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_CUSTOM_GIF_FRAMES: usize = 120;
pub const MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES: usize = 64 * 1024 * 1024;

/// 扫描当前角色包与已安装内置角色的窗口栖息/攀爬补充画格目录。
/// 仅匹配已知内置 manifest ID，不替第三方自定义角色包替换毛色。
pub(super) fn discover_perch_role_dirs(
    keys_dir: &Path,
    landmarks: &mut LandmarkBook,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let supplement = keys_dir
        .parent()
        .and_then(|p| std::fs::read(p.join("pet-manifest.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|m| match m.get("id")?.as_str()? {
            "peek-gray-cat" => Some("peek-gray-cat"),
            "siamese-seal-point" => Some("siamese-seal-point"),
            "orange-tabby-real-walk" => Some("orange-tabby-real-walk"),
            _ => None,
        })
        .and_then(|id| {
            AssetPaths::discover()
                .ok()
                .map(|base| base.keys_dir.join("perch-roles").join(id))
        });
    let candidates = || std::iter::once(keys_dir).chain(supplement.as_deref());
    let perch_keys = candidates()
        .find(|p| {
            (0..FRAME_COUNT)
                .all(|i| resolve_key_image_path(p, &format!("{CLIP}-{i:02}")).is_file())
                && landmarks.read_perch_marks::<FRAME_COUNT>(p, CLIP)
        })
        .map(Path::to_path_buf);
    let climb_keys = candidates()
        .find(|p| {
            (0..CLIMB_FRAMES)
                .all(|i| resolve_key_image_path(p, &format!("{CLIMB_CLIP}-{i:02}")).is_file())
                && landmarks.read_perch_marks::<CLIMB_FRAMES>(p, CLIMB_CLIP)
        })
        .map(Path::to_path_buf);
    (perch_keys, climb_keys)
}

impl Jb6Atlas {
    pub(super) fn load_custom_gifs_from_dir(
        actions_dir: &Path,
        landmarks: &Arc<LandmarkBook>,
        clips: &mut HashMap<String, ClipData>,
    ) {
        let Ok(entries) = std::fs::read_dir(actions_dir) else {
            return;
        };
        let mut gif_paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
            })
            .collect();
        gif_paths.sort_by(|a, b| {
            let a_key = a
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let b_key = b
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            a_key.cmp(&b_key).then_with(|| a.file_name().cmp(&b.file_name()))
        });

        let mut remaining_budget = MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES;
        for path in gif_paths {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if matches!(
                stem,
                "01-sit-blink"
                    | "02-sleep-breathe"
                    | "03-walk-right"
                    | "04-wake-to-stand"
                    | "05-stretch"
                    | "06-groom"
                    | "07-play"
                    | "08-roll"
                    | "09-petted-head"
                    | "10-eat"
            ) {
                continue;
            }
            if remaining_budget < FRAME_BYTES {
                eprintln!(
                    "[pawkit-pet] 跳过自定义动图 {:?}: 累计解码内存预算已耗尽（上限 {} 字节）",
                    path, MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES
                );
                continue;
            }
            match Self::load_gif_clip_with_budget(
                &path,
                stem,
                landmarks.as_ref(),
                MAX_CUSTOM_GIF_FRAMES,
                remaining_budget,
            ) {
                Ok((clip, consumed_bytes)) => {
                    remaining_budget = remaining_budget.saturating_sub(consumed_bytes);
                    clips.insert(stem.to_string(), clip);
                }
                Err(err) => {
                    eprintln!("[pawkit-pet] 跳过自定义动图 {:?}: {err}", path);
                }
            }
        }
    }

    /// 纯 Rust 原生 `.gif` 动图解码器（基于 `weezl` LZW，支持 GIF87a/GIF89a 帧延迟、透明色与处置方式）。
    pub fn load_gif_clip(
        gif_path: &Path,
        name: &str,
        landmarks: &LandmarkBook,
    ) -> Result<ClipData, String> {
        let (clip, _) = Self::load_gif_clip_with_budget(
            gif_path,
            name,
            landmarks,
            MAX_CUSTOM_GIF_FRAMES,
            MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES,
        )?;
        Ok(clip)
    }

    pub(super) fn load_gif_clip_with_budget(
        gif_path: &Path,
        name: &str,
        landmarks: &LandmarkBook,
        max_frames: usize,
        remaining_decoded_bytes: usize,
    ) -> Result<(ClipData, usize), String> {
        let file_len = std::fs::metadata(gif_path)
            .map_err(|e| format!("读取动图元数据 {:?} 失败: {e}", gif_path))?
            .len();
        if file_len > MAX_CUSTOM_GIF_FILE_BYTES {
            return Err(format!(
                "动图 {:?} 文件大小 {} 字节超过上限 {} 字节",
                gif_path, file_len, MAX_CUSTOM_GIF_FILE_BYTES
            ));
        }
        let bytes =
            std::fs::read(gif_path).map_err(|e| format!("读取动图 {:?} 失败: {e}", gif_path))?;
        if bytes.len() as u64 > MAX_CUSTOM_GIF_FILE_BYTES {
            return Err(format!(
                "动图 {:?} 文件大小 {} 字节超过上限 {} 字节",
                gif_path,
                bytes.len(),
                MAX_CUSTOM_GIF_FILE_BYTES
            ));
        }
        if bytes.len() < 13 || (&bytes[0..6] != b"GIF87a" && &bytes[0..6] != b"GIF89a") {
            return Err(format!("无效的 GIF 文件头: {:?}", gif_path));
        }
        let screen_w = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        let screen_h = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        if screen_w == 0 || screen_h == 0 || screen_w > 2048 || screen_h > 2048 {
            return Err(format!("不支持的 GIF 尺寸 {screen_w}x{screen_h}: {:?}", gif_path));
        }
        let packed = bytes[10];
        let mut pos = 13usize;
        let global_palette = if (packed & 0x80) != 0 {
            let entries = 1usize << ((packed & 0x07) + 1);
            let byte_len = entries * 3;
            if pos + byte_len > bytes.len() {
                return Err("GIF 全局调色板截断".into());
            }
            let pal = bytes[pos..pos + byte_len].to_vec();
            pos += byte_len;
            Some(pal)
        } else {
            None
        };

        let mut canvas = vec![0u8; screen_w * screen_h * 4];
        let mut sources = Vec::new();
        let mut durations_ms = Vec::new();
        let mut decoded_bytes: usize = 0;

        let mut delay_ms: u32 = 100;
        let mut trans_idx: Option<u8> = None;
        let mut disposal: u8 = 0;

        while pos < bytes.len() {
            let marker = bytes[pos];
            pos += 1;
            match marker {
                0x3B => break,
                0x21 => {
                    if pos >= bytes.len() {
                        break;
                    }
                    let ext_label = bytes[pos];
                    pos += 1;
                    if ext_label == 0xF9 {
                        if pos < bytes.len() {
                            let blk_len = bytes[pos] as usize;
                            pos += 1;
                            if blk_len >= 4 && pos + blk_len <= bytes.len() {
                                let gce = bytes[pos];
                                disposal = (gce >> 2) & 0x07;
                                let delay_cs =
                                    u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]) as u32;
                                delay_ms = (delay_cs * 10).max(20);
                                trans_idx = if (gce & 0x01) != 0 {
                                    Some(bytes[pos + 3])
                                } else {
                                    None
                                };
                            }
                            pos = (pos + blk_len).min(bytes.len());
                        }
                        while pos < bytes.len() {
                            let n = bytes[pos] as usize;
                            pos += 1;
                            if n == 0 {
                                break;
                            }
                            pos = (pos + n).min(bytes.len());
                        }
                    } else {
                        while pos < bytes.len() {
                            let n = bytes[pos] as usize;
                            pos += 1;
                            if n == 0 {
                                break;
                            }
                            pos = (pos + n).min(bytes.len());
                        }
                    }
                }
                0x2C => {
                    if pos + 9 > bytes.len() {
                        break;
                    }
                    if sources.len() >= max_frames {
                        return Err(format!(
                            "动图 {:?} 帧数超过上限 {} 帧",
                            gif_path, max_frames
                        ));
                    }
                    let next_decoded_bytes = decoded_bytes.saturating_add(FRAME_BYTES);
                    if next_decoded_bytes > remaining_decoded_bytes {
                        return Err(format!(
                            "动图 {:?} 解码后内存 {} 字节超过剩余预算 {} 字节",
                            gif_path, next_decoded_bytes, remaining_decoded_bytes
                        ));
                    }
                    let fx = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
                    let fy = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
                    let fw = u16::from_le_bytes([bytes[pos + 4], bytes[pos + 5]]) as usize;
                    let fh = u16::from_le_bytes([bytes[pos + 6], bytes[pos + 7]]) as usize;
                    let ipacked = bytes[pos + 8];
                    pos += 9;

                    let local_palette = if (ipacked & 0x80) != 0 {
                        let entries = 1usize << ((ipacked & 0x07) + 1);
                        let byte_len = entries * 3;
                        if pos + byte_len > bytes.len() {
                            return Err("GIF 局部调色板截断".into());
                        }
                        let pal = bytes[pos..pos + byte_len].to_vec();
                        pos += byte_len;
                        Some(pal)
                    } else {
                        None
                    };
                    if pos >= bytes.len() {
                        break;
                    }
                    let min_code_size = bytes[pos];
                    pos += 1;
                    if !(2..=11).contains(&min_code_size) {
                        return Err(format!(
                            "无效的 GIF LZW 码长 {min_code_size}: {:?}",
                            gif_path
                        ));
                    }
                    let mut compressed = Vec::new();
                    while pos < bytes.len() {
                        let n = bytes[pos] as usize;
                        pos += 1;
                        if n == 0 {
                            break;
                        }
                        let end = (pos + n).min(bytes.len());
                        compressed.extend_from_slice(&bytes[pos..end]);
                        pos = end;
                    }

                    let palette = local_palette
                        .as_deref()
                        .or(global_palette.as_deref())
                        .ok_or_else(|| "GIF 缺少调色板".to_string())?;
                    let mut decoder =
                        weezl::decode::Decoder::new(weezl::BitOrder::Lsb, min_code_size);
                    let indices = decoder
                        .decode(&compressed)
                        .map_err(|e| format!("GIF LZW 解码失败: {e}"))?;

                    let prev_canvas = if disposal == 3 {
                        Some(canvas.clone())
                    } else {
                        None
                    };

                    let interlaced = (ipacked & 0x40) != 0;
                    let mut row_map = Vec::with_capacity(fh);
                    if interlaced {
                        for (start, step) in [(0usize, 8usize), (4, 8), (2, 4), (1, 2)] {
                            let mut r = start;
                            while r < fh {
                                row_map.push(r);
                                r += step;
                            }
                        }
                    } else {
                        row_map.extend(0..fh);
                    }

                    for (src_row, &dst_rel_y) in row_map.iter().enumerate() {
                        let cy = fy + dst_rel_y;
                        if cy >= screen_h {
                            continue;
                        }
                        let row_base = src_row * fw;
                        for dx in 0..fw {
                            let cx = fx + dx;
                            if cx >= screen_w || row_base + dx >= indices.len() {
                                continue;
                            }
                            let cidx = indices[row_base + dx];
                            if Some(cidx) == trans_idx {
                                continue;
                            }
                            let p_off = cidx as usize * 3;
                            if p_off + 2 < palette.len() {
                                let dst_off = (cy * screen_w + cx) * 4;
                                canvas[dst_off] = palette[p_off];
                                canvas[dst_off + 1] = palette[p_off + 1];
                                canvas[dst_off + 2] = palette[p_off + 2];
                                canvas[dst_off + 3] = 255;
                            }
                        }
                    }

                    let mut frame_256 = Self::fit_rgba_to_256(&canvas, screen_w, screen_h);
                    Self::key_light_neutral_bg_if_opaque(&mut frame_256);
                    Self::soften_binary_gif_alpha(&mut frame_256);
                    let frame_idx = sources.len();
                    let right = Self::build_pose_frame_right(
                        name, frame_idx, name, frame_idx, &frame_256, landmarks,
                    );
                    sources.push(FrameSource::Eager(right));
                    durations_ms.push(delay_ms);
                    decoded_bytes = next_decoded_bytes;

                    if disposal == 2 {
                        for ry in 0..fh {
                            let cy = fy + ry;
                            if cy >= screen_h {
                                continue;
                            }
                            for rx in 0..fw {
                                let cx = fx + rx;
                                if cx < screen_w {
                                    let dst_off = (cy * screen_w + cx) * 4;
                                    canvas[dst_off..dst_off + 4].fill(0);
                                }
                            }
                        }
                    } else if let Some(prev) = prev_canvas {
                        canvas = prev;
                    }

                    delay_ms = 100;
                    trans_idx = None;
                    disposal = 0;
                }
                _ => break,
            }
        }

        if sources.is_empty() {
            return Err(format!("GIF 未解码出任何有效画格: {:?}", gif_path));
        }
        let avg_ms =
            durations_ms.iter().copied().sum::<u32>().max(1) as f64 / durations_ms.len() as f64;
        Ok((
            ClipData::from_sources(
                name.to_string(),
                1000.0 / avg_ms,
                sources,
                durations_ms,
                Arc::new(landmarks.clone()),
            ),
            decoded_bytes,
        ))
    }

    fn fit_rgba_to_256(src: &[u8], w: usize, h: usize) -> Box<[u8; FRAME_BYTES]> {
        let mut out = Box::new([0u8; FRAME_BYTES]);
        if w == FRAME_SIZE && h == FRAME_SIZE {
            out.copy_from_slice(src);
            return out;
        }
        let rgba = image::RgbaImage::from_raw(w as u32, h as u32, src.to_vec())
            .expect("valid GIF canvas dimensions");
        let resized = image::imageops::resize(
            &rgba,
            FRAME_SIZE as u32,
            FRAME_SIZE as u32,
            image::imageops::FilterType::Triangle,
        );
        out.copy_from_slice(resized.as_raw());
        out
    }

    /// 快速读取 GIF 每帧原生延迟（毫秒），避免无谓像素解码。
    pub(super) fn read_gif_durations_ms(gif_path: &Path) -> Result<Vec<u32>, String> {
        let bytes =
            std::fs::read(gif_path).map_err(|e| format!("读取动图 {:?} 失败: {e}", gif_path))?;
        if bytes.len() < 13 || (&bytes[0..6] != b"GIF87a" && &bytes[0..6] != b"GIF89a") {
            return Err(format!("无效的 GIF 文件头: {:?}", gif_path));
        }
        let packed = bytes[10];
        let mut pos = 13usize;
        if (packed & 0x80) != 0 {
            let entries = 1usize << ((packed & 0x07) + 1);
            pos = pos.saturating_add(entries * 3);
        }
        let mut durations = Vec::new();
        let mut delay_ms: u32 = 100;
        while pos < bytes.len() {
            let marker = bytes[pos];
            pos += 1;
            match marker {
                0x3B => break,
                0x21 => {
                    if pos >= bytes.len() {
                        break;
                    }
                    let ext_label = bytes[pos];
                    pos += 1;
                    if ext_label == 0xF9 && pos < bytes.len() {
                        let blk_len = bytes[pos] as usize;
                        pos += 1;
                        if blk_len >= 4 && pos + blk_len <= bytes.len() {
                            let delay_cs =
                                u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]) as u32;
                            delay_ms = (delay_cs * 10).max(20);
                        }
                        pos = (pos + blk_len).min(bytes.len());
                    }
                    while pos < bytes.len() {
                        let n = bytes[pos] as usize;
                        pos += 1;
                        if n == 0 {
                            break;
                        }
                        pos = (pos + n).min(bytes.len());
                    }
                }
                0x2C => {
                    if pos + 9 > bytes.len() {
                        break;
                    }
                    let ipacked = bytes[pos + 8];
                    pos += 9;
                    if (ipacked & 0x80) != 0 {
                        let entries = 1usize << ((ipacked & 0x07) + 1);
                        pos = pos.saturating_add(entries * 3);
                    }
                    if pos >= bytes.len() {
                        break;
                    }
                    pos += 1; // min_code_size
                    while pos < bytes.len() {
                        let n = bytes[pos] as usize;
                        pos += 1;
                        if n == 0 {
                            break;
                        }
                        pos = (pos + n).min(bytes.len());
                    }
                    durations.push(delay_ms);
                    delay_ms = 100;
                }
                _ => break,
            }
        }
        if durations.is_empty() {
            Err(format!("GIF 未包含有效帧延迟: {:?}", gif_path))
        } else {
            Ok(durations)
        }
    }

    /// 若 GIF 帧自带不透明浅灰/米白矩形背景（未设透明索引），从画布四边泛洪抠除背景以防出现白框。
    fn key_light_neutral_bg_if_opaque(rgba: &mut [u8; FRAME_BYTES]) {
        if rgba.as_chunks::<4>().0.iter().any(|px| px[3] < 255) {
            return;
        }
        let mut border_light = 0usize;
        let mut border_total = 0usize;
        for y in 0..FRAME_SIZE {
            for x in 0..FRAME_SIZE {
                if !(4..FRAME_SIZE - 4).contains(&y) || !(4..FRAME_SIZE - 4).contains(&x) {
                    let i = (y * FRAME_SIZE + x) * 4;
                    let (r, g, b) = (rgba[i], rgba[i + 1], rgba[i + 2]);
                    let lum = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
                    let sat = r.max(g).max(b).saturating_sub(r.min(g).min(b));
                    if lum >= 235.0 && sat <= 18 {
                        border_light += 1;
                    }
                    border_total += 1;
                }
            }
        }
        if border_light * 20 < border_total * 19 {
            return;
        }
        let is_bg_cand = |idx: usize| -> bool {
            let i = idx * 4;
            let (r, g, b) = (rgba[i], rgba[i + 1], rgba[i + 2]);
            let lum = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
            let sat = r.max(g).max(b).saturating_sub(r.min(g).min(b));
            lum >= 241.0 && sat <= 13
        };
        let mut visited = vec![false; FRAME_SIZE * FRAME_SIZE];
        let mut queue = std::collections::VecDeque::with_capacity(4096);
        for x in 0..FRAME_SIZE {
            for y in [0usize, FRAME_SIZE - 1] {
                let idx = y * FRAME_SIZE + x;
                if is_bg_cand(idx) && !visited[idx] {
                    visited[idx] = true;
                    queue.push_back(idx);
                }
            }
        }
        for y in 0..FRAME_SIZE {
            for x in [0usize, FRAME_SIZE - 1] {
                let idx = y * FRAME_SIZE + x;
                if is_bg_cand(idx) && !visited[idx] {
                    visited[idx] = true;
                    queue.push_back(idx);
                }
            }
        }
        while let Some(idx) = queue.pop_front() {
            let x = idx % FRAME_SIZE;
            let y = idx / FRAME_SIZE;
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < FRAME_SIZE && ny < FRAME_SIZE {
                    let nidx = ny * FRAME_SIZE + nx;
                    if !visited[nidx] && is_bg_cand(nidx) {
                        visited[nidx] = true;
                        queue.push_back(nidx);
                    }
                }
            }
        }
        for (idx, is_bg) in visited.into_iter().enumerate() {
            if is_bg {
                rgba[idx * 4..idx * 4 + 4].fill(0);
            }
        }
    }

    fn soften_binary_gif_alpha(rgba: &mut [u8; FRAME_BYTES]) {
        if rgba.as_chunks::<4>().0.iter().any(|px| (1..=254).contains(&px[3])) {
            return;
        }
        let mut orig_a = [0u8; FRAME_SIZE * FRAME_SIZE];
        for (dst, src) in orig_a.iter_mut().zip(rgba.as_chunks::<4>().0) {
            *dst = src[3];
        }
        for y in 0..FRAME_SIZE {
            let oy = y.saturating_sub(1);
            let dy = (y + 1).min(FRAME_SIZE - 1);
            for x in 0..FRAME_SIZE {
                let idx = y * FRAME_SIZE + x;
                let a = orig_a[idx] as u32;
                if a == 0 {
                    continue;
                }
                let ox = x.saturating_sub(1);
                let rx = (x + 1).min(FRAME_SIZE - 1);
                let card = (orig_a[oy * FRAME_SIZE + x] > 0) as u32
                    + (orig_a[dy * FRAME_SIZE + x] > 0) as u32
                    + (orig_a[y * FRAME_SIZE + ox] > 0) as u32
                    + (orig_a[y * FRAME_SIZE + rx] > 0) as u32;
                if card < 4 {
                    let diag = (orig_a[oy * FRAME_SIZE + ox] > 0) as u32
                        + (orig_a[oy * FRAME_SIZE + rx] > 0) as u32
                        + (orig_a[dy * FRAME_SIZE + ox] > 0) as u32
                        + (orig_a[dy * FRAME_SIZE + rx] > 0) as u32;
                    let new_a = ((a * (8 + 2 * card + diag) + 12) / 24).clamp(1, 255) as u8;
                    rgba[idx * 4 + 3] = new_a;
                }
            }
        }
    }

    pub(super) fn downscale_if_oversized(img: image::RgbaImage, max_dim: u32) -> image::RgbaImage {
        let (w, h) = img.dimensions();
        let longest = w.max(h);
        if longest <= max_dim {
            return img;
        }
        let scale = max_dim as f64 / longest as f64;
        let new_w = ((w as f64 * scale).round() as u32).clamp(1, max_dim);
        let new_h = ((h as f64 * scale).round() as u32).clamp(1, max_dim);
        image::imageops::resize(&img, new_w, new_h, image::imageops::FilterType::Lanczos3)
    }
}
