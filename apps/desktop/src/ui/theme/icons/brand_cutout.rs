use super::event_badges::{BrandImage, PawBagIcon};
use super::super::palettes::with_alpha_scaled;
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};

/// 清除与外缘或透明边缘连通的浅白卡片背景（保留内部被轮廓包围的白色主体，例如企鹅肚皮与双眼），
/// 并对 1px 抗锯齿交界像素执行无白边透明羽化。
pub(super) fn strip_edge_connected_light_bg(rgba: &mut [u8], w: usize, h: usize) {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return;
    }
    let is_light_bg = |px: &[u8]| -> bool {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        if a <= 24 {
            return true;
        }
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        max_c - min_c <= 22 && min_c >= 225
    };

    let orig = rgba.to_vec();
    let total = w * h;
    let mut visited = vec![false; total];
    let mut queue = std::collections::VecDeque::with_capacity(w * 2 + h * 2);

    let try_seed = |x: usize, y: usize, visited: &mut [bool], queue: &mut std::collections::VecDeque<(usize, usize)>| {
        let idx = y * w + x;
        if !visited[idx] && is_light_bg(&orig[idx * 4..idx * 4 + 4]) {
            visited[idx] = true;
            queue.push_back((x, y));
        }
    };
    for x in 0..w {
        try_seed(x, 0, &mut visited, &mut queue);
        if h > 1 {
            try_seed(x, h - 1, &mut visited, &mut queue);
        }
    }
    for y in 1..h.saturating_sub(1) {
        try_seed(0, y, &mut visited, &mut queue);
        if w > 1 {
            try_seed(w - 1, y, &mut visited, &mut queue);
        }
    }

    while let Some((x, y)) = queue.pop_front() {
        let neighbors = [
            (x > 0).then(|| (x - 1, y)),
            (x + 1 < w).then(|| (x + 1, y)),
            (y > 0).then(|| (x, y - 1)),
            (y + 1 < h).then(|| (x, y + 1)),
        ];
        for (nx, ny) in neighbors.into_iter().flatten() {
            let nidx = ny * w + nx;
            if !visited[nidx] && is_light_bg(&orig[nidx * 4..nidx * 4 + 4]) {
                visited[nidx] = true;
                queue.push_back((nx, ny));
            }
        }
    }

    for (idx, &is_bg) in visited.iter().enumerate() {
        if is_bg {
            let off = idx * 4;
            rgba[off] = 0;
            rgba[off + 1] = 0;
            rgba[off + 2] = 0;
            rgba[off + 3] = 0;
        }
    }

    // 标记与外部背景直接四邻接的 1px 轮廓交界像素
    let mut is_boundary = vec![false; total];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if visited[idx] {
                continue;
            }
            let touches_bg = (x > 0 && visited[idx - 1])
                || (x + 1 < w && visited[idx + 1])
                || (y > 0 && visited[idx - w])
                || (y + 1 < h && visited[idx + w]);
            if touches_bg {
                is_boundary[idx] = true;
            }
        }
    }

    // 对 1px 抗锯齿交界像素基于局部前景色与背景色执行去白边反混合
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if !is_boundary[idx] {
                continue;
            }
            let off = idx * 4;
            let orig_a = orig[off + 3];
            if orig_a == 0 {
                continue;
            }
            let (mut br, mut bg, mut bb, mut bc) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            let (mut fr, mut fg, mut fb, mut fc) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            for dy in -1_isize..=1 {
                let ny = y as isize + dy;
                if ny < 0 || ny >= h as isize {
                    continue;
                }
                for dx in -1_isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as isize + dx;
                    if nx < 0 || nx >= w as isize {
                        continue;
                    }
                    let nidx = ny as usize * w + nx as usize;
                    let noff = nidx * 4;
                    let na = orig[noff + 3];
                    if na < 200 {
                        continue;
                    }
                    if visited[nidx] {
                        br += orig[noff] as f32;
                        bg += orig[noff + 1] as f32;
                        bb += orig[noff + 2] as f32;
                        bc += 1.0;
                    } else if !is_boundary[nidx] {
                        fr += orig[noff] as f32;
                        fg += orig[noff + 1] as f32;
                        fb += orig[noff + 2] as f32;
                        fc += 1.0;
                    }
                }
            }
            let (bg_r, bg_g, bg_b) = if bc > 0.0 {
                (br / bc, bg / bc, bb / bc)
            } else {
                (250.0, 250.0, 250.0)
            };
            let (r, g, b) = (orig[off] as f32, orig[off + 1] as f32, orig[off + 2] as f32);
            let mut handled = false;
            if fc > 0.0 {
                let (fg_r, fg_g, fg_b) = (fr / fc, fg / fc, fb / fc);
                let (dr, dg, db) = (fg_r - bg_r, fg_g - bg_g, fg_b - bg_b);
                let norm_sq = dr * dr + dg * dg + db * db;
                if norm_sq >= 400.0 {
                    let t = (((r - bg_r) * dr + (g - bg_g) * dg + (b - bg_b) * db) / norm_sq)
                        .clamp(0.0, 1.0);
                    let (pr, pg, pb) = (bg_r + dr * t, bg_g + dg * t, bg_b + db * t);
                    let err_sq = (r - pr) * (r - pr) + (g - pg) * (g - pg) + (b - pb) * (b - pb);
                    if err_sq <= 36.0 * 36.0 {
                        handled = true;
                        if t < 0.03 {
                            rgba[off] = 0;
                            rgba[off + 1] = 0;
                            rgba[off + 2] = 0;
                            rgba[off + 3] = 0;
                        } else if t < 0.96 {
                            rgba[off] = fg_r.round().clamp(0.0, 255.0) as u8;
                            rgba[off + 1] = fg_g.round().clamp(0.0, 255.0) as u8;
                            rgba[off + 2] = fg_b.round().clamp(0.0, 255.0) as u8;
                            rgba[off + 3] = (orig_a as f32 * t).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
            if !handled {
                let min_c = orig[off].min(orig[off + 1]).min(orig[off + 2]);
                let max_c = orig[off].max(orig[off + 1]).max(orig[off + 2]);
                if fc == 0.0 || (min_c >= 180 && max_c - min_c <= 42) {
                    let a_min = ((bg_r - r) / bg_r.max(1.0))
                        .max((bg_g - g) / bg_g.max(1.0))
                        .max((bg_b - b) / bg_b.max(1.0))
                        .clamp(0.0, 1.0);
                    if a_min < 0.03 {
                        rgba[off] = 0;
                        rgba[off + 1] = 0;
                        rgba[off + 2] = 0;
                        rgba[off + 3] = 0;
                    } else if a_min < 0.96 {
                        rgba[off] = ((r - (1.0 - a_min) * bg_r) / a_min).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 1] = ((g - (1.0 - a_min) * bg_g) / a_min).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 2] = ((b - (1.0 - a_min) * bg_b) / a_min).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 3] = (orig_a as f32 * a_min).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

/// 将透明底品牌图标紧致裁切到非透明主体包围盒，保持原纵横比居中缩放至 128×128（四周预留 ~4% 留白），不叠加任何白底圆角框。
pub(super) fn tight_crop_transparent_brand_image(src: &egui::ColorImage) -> egui::ColorImage {
    const OUT: usize = 128;
    const PAD_FRAC: f32 = 0.04;
    let [sw, sh] = src.size;
    if sw == 0 || sh == 0 {
        return src.clone();
    }

    let mut min_x = sw;
    let mut min_y = sh;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut found = false;
    for y in 0..sh {
        for x in 0..sw {
            if src.pixels[y * sw + x].a() > 8 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !found {
        return src.clone();
    }

    let bw = (max_x - min_x + 1) as f32;
    let bh = (max_y - min_y + 1) as f32;
    let side = bw.max(bh) / (1.0 - 2.0 * PAD_FRAC);
    let cx = (min_x + max_x + 1) as f32 * 0.5;
    let cy = (min_y + max_y + 1) as f32 * 0.5;
    let crop_x0 = cx - side * 0.5;
    let crop_y0 = cy - side * 0.5;

    let sample = |x: isize, y: isize| -> [f32; 4] {
        if x < 0 || x >= sw as isize || y < 0 || y >= sh as isize {
            return [0.0; 4];
        }
        let p = src.pixels[y as usize * sw + x as usize];
        // egui Color32 内部为预乘 sRGBA，直接双线性插值零黑边
        [p.r() as f32, p.g() as f32, p.b() as f32, p.a() as f32]
    };

    let mut pixels = Vec::with_capacity(OUT * OUT);
    for oy in 0..OUT {
        let sy = crop_y0 + ((oy as f32 + 0.5) / OUT as f32) * side - 0.5;
        let y0 = sy.floor() as isize;
        let fy = sy - y0 as f32;
        for ox in 0..OUT {
            let sx = crop_x0 + ((ox as f32 + 0.5) / OUT as f32) * side - 0.5;
            let x0 = sx.floor() as isize;
            let fx = sx - x0 as f32;

            let p00 = sample(x0, y0);
            let p10 = sample(x0 + 1, y0);
            let p01 = sample(x0, y0 + 1);
            let p11 = sample(x0 + 1, y0 + 1);
            let c = std::array::from_fn::<f32, 4, _>(|i| {
                let top = p00[i] + (p10[i] - p00[i]) * fx;
                let bot = p01[i] + (p11[i] - p01[i]) * fx;
                top + (bot - top) * fy
            });
            let a = c[3].round().clamp(0.0, 255.0) as u8;
            let r = (c[0].round().clamp(0.0, 255.0) as u8).min(a);
            let g = (c[1].round().clamp(0.0, 255.0) as u8).min(a);
            let b = (c[2].round().clamp(0.0, 255.0) as u8).min(a);
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    egui::ColorImage {
        size: [OUT, OUT],
        pixels,
    }
}

fn brand_uses_transparent_tight_crop(icon: PawBagIcon) -> bool {
    matches!(icon, PawBagIcon::Qq | PawBagIcon::WeCom | PawBagIcon::Feishu)
}

pub(super) fn paint_brand_icon(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    icon: PawBagIcon,
    alpha: f32,
    angle: f32,
) {
    let Some((name, asset)) = icon.brand_image() else {
        return;
    };
    let ctx = painter.ctx();
    let cache_id = egui::Id::new(name);
    let texture = ctx
        .data(|data| data.get_temp::<egui::TextureHandle>(cache_id))
        .unwrap_or_else(|| {
            let mut image = match asset {
                BrandImage::Raster(bytes) => {
                    let mut rgba = image::load_from_memory(bytes)
                        .expect("embedded app icon should be a valid image")
                        .into_rgba8();
                    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
                    if matches!(icon, PawBagIcon::Qq | PawBagIcon::WeCom) {
                        strip_edge_connected_light_bg(rgba.as_mut(), w, h);
                    }
                    egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw())
                }
                BrandImage::Svg(bytes) => egui_extras::image::load_svg_bytes_with_size(
                    bytes,
                    Some(egui::load::SizeHint::Size(128, 128)),
                )
                .expect("embedded app icon should be a valid SVG"),
            };
            if brand_uses_transparent_tight_crop(icon) {
                image = tight_crop_transparent_brand_image(&image);
            }
            let handle = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
            ctx.data_mut(|data| data.insert_temp(cache_id, handle.clone()));
            handle
        });

    let mut mesh = egui::Mesh::with_texture(texture.id());
    mesh.add_rect_with_uv(
        Rect::from_center_size(center, Vec2::splat(2.0 * radius)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        with_alpha_scaled(Color32::WHITE, alpha),
    );
    mesh.rotate(egui::emath::Rot2::from_angle(angle), center);
    painter.add(egui::Shape::mesh(mesh));
}
