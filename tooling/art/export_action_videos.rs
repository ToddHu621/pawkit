//! 将小兜 · Pawkit 当前全部 20 种动作与交互逐一通过真实 `StageEvaluator` 60fps 渲染管线导出为高清 MP4 预览视频。

use pawkit::config::{Activity, AssetPaths, EdgeDock, Personality, SittingAction};
use pawkit::pet::behavior::{Behavior, Phase, StageEvaluator};
use pawkit::pet::jb6_book::{CroppedProp, Jb6Atlas, FRAME_SIZE};
use pawkit::shell::native_stage::PeekTransform;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

const FPS: u32 = 60;
const DT: f64 = 1.0 / (FPS as f64);

struct Mp4Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    width: usize,
    height: usize,
    rgb_buf: Vec<u8>,
    frames: usize,
}

impl Mp4Encoder {
    fn create(ffmpeg: &str, out_path: &Path, width: usize, height: usize) -> Self {
        assert!(width % 2 == 0 && height % 2 == 0, "yuv420p 要求宽高为偶数");
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).expect("创建输出目录失败");
        }
        let size_arg = format!("{width}x{height}");
        let fps_arg = format!("{FPS}");
        let mut child = Command::new(ffmpeg)
            .args([
                "-y",
                "-loglevel",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-s",
                &size_arg,
                "-r",
                &fps_arg,
                "-i",
                "-",
                "-an",
                "-c:v",
                "libx264",
                "-preset",
                "fast",
                "-crf",
                "15",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
            ])
            .arg(out_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("启动 ffmpeg 失败");
        let stdin = child.stdin.take();
        Self {
            child,
            stdin,
            width,
            height,
            rgb_buf: vec![0u8; width * height * 3],
            frames: 0,
        }
    }

    fn write_frame(&mut self, rgba_canvas: &[u8]) {
        assert_eq!(rgba_canvas.len(), self.width * self.height * 4);
        for (src, dst) in rgba_canvas
            .chunks_exact(4)
            .zip(self.rgb_buf.chunks_exact_mut(3))
        {
            dst[0] = src[0];
            dst[1] = src[1];
            dst[2] = src[2];
        }
        if let Some(stdin) = &mut self.stdin {
            stdin.write_all(&self.rgb_buf).expect("写入视频帧失败");
        }
        self.frames += 1;
    }

    fn finish(mut self) -> usize {
        drop(self.stdin.take());
        let status = self.child.wait().expect("等待 ffmpeg 结束失败");
        assert!(status.success(), "ffmpeg 编码返回非零状态: {status}");
        self.frames
    }
}

/// 生成温润柔和的桌面背景（上浅暖米白 -> 下柔鼠尾草米灰 + 地面分界线），突出进宝毛发边缘细节。
fn fill_studio_backdrop(canvas: &mut [u8], w: usize, h: usize, floor_y: f32) {
    for y in 0..h {
        let yf = y as f32;
        let t = (yf / (h.max(1) as f32)).clamp(0.0, 1.0);
        let is_floor = yf >= floor_y;
        let (mut r, mut g, mut b) = if !is_floor {
            (
                245.0 - 14.0 * t,
                241.0 - 13.0 * t,
                233.0 - 14.0 * t,
            )
        } else {
            let ft = ((yf - floor_y) / (h as f32 - floor_y).max(1.0)).clamp(0.0, 1.0);
            (
                226.0 - 10.0 * ft,
                221.0 - 10.0 * ft,
                211.0 - 10.0 * ft,
            )
        };
        if (yf - floor_y).abs() < 1.0 {
            r -= 10.0;
            g -= 10.0;
            b -= 10.0;
        }
        let cr = r.round().clamp(0.0, 255.0) as u8;
        let cg = g.round().clamp(0.0, 255.0) as u8;
        let cb = b.round().clamp(0.0, 255.0) as u8;
        let row = y * w * 4;
        for x in 0..w {
            let i = row + x * 4;
            canvas[i] = cr;
            canvas[i + 1] = cg;
            canvas[i + 2] = cb;
            canvas[i + 3] = 255;
        }
    }
}

#[inline]
fn blend_premul(dst: &mut [u8], pr: f32, pg: f32, pb: f32, pa: f32) {
    if pa <= 0.5 {
        return;
    }
    let inv = (1.0 - pa / 255.0).clamp(0.0, 1.0);
    dst[0] = (pr + dst[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[1] = (pg + dst[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[2] = (pb + dst[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
}

fn draw_ellipse_shadow(
    canvas: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    max_alpha: f32,
) {
    let x0 = ((cx - rx - 2.0).floor() as isize).max(0) as usize;
    let x1 = ((cx + rx + 2.0).ceil() as isize).min(w as isize - 1) as usize;
    let y0 = ((cy - ry - 2.0).floor() as isize).max(0) as usize;
    let y1 = ((cy + ry + 2.0).ceil() as isize).min(h as isize - 1) as usize;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5 - cx) / rx.max(1.0);
            let dy = (y as f32 + 0.5 - cy) / ry.max(1.0);
            let d2 = dx * dx + dy * dy;
            if d2 < 1.0 {
                let wgt = (1.0 - d2).powi(2);
                let a = max_alpha * wgt;
                let s = a / 255.0;
                let i = (y * w + x) * 4;
                blend_premul(&mut canvas[i..i + 4], 54.0 * s, 36.0 * s, 20.0 * s, a);
            }
        }
    }
}

fn sample_rgba_bilinear_wh(
    tex: &[u8],
    tw: usize,
    th: usize,
    fx: f32,
    fy: f32,
) -> [f32; 4] {
    if fx < -0.5 || fy < -0.5 || fx > tw as f32 - 0.5 || fy > th as f32 - 0.5 {
        return [0.0; 4];
    }
    let cx = fx.clamp(0.0, (tw - 1) as f32);
    let cy = fy.clamp(0.0, (th - 1) as f32);
    let x0 = cx.floor() as usize;
    let y0 = cy.floor() as usize;
    let x1 = (x0 + 1).min(tw - 1);
    let y1 = (y0 + 1).min(th - 1);
    let tx = cx - x0 as f32;
    let ty = cy - y0 as f32;
    let p00 = &tex[(y0 * tw + x0) * 4..][..4];
    let p10 = &tex[(y0 * tw + x1) * 4..][..4];
    let p01 = &tex[(y1 * tw + x0) * 4..][..4];
    let p11 = &tex[(y1 * tw + x1) * 4..][..4];
    let mut out = [0.0f32; 4];
    for c in 0..4 {
        let top = p00[c] as f32 + (p10[c] as f32 - p00[c] as f32) * tx;
        let bot = p01[c] as f32 + (p11[c] as f32 - p01[c] as f32) * tx;
        out[c] = top + (bot - top) * ty;
    }
    out
}

/// 亚像素双线性采样绘制任意预乘 RGBA 贴图（严格复刻 `paint_subpixel_quad`）。
#[allow(clippy::too_many_arguments)]
fn blit_premul_subpixel(
    canvas: &mut [u8],
    cw: usize,
    ch: usize,
    tex: &[u8],
    tw: usize,
    th: usize,
    rx: f32,
    ry: f32,
    rw: f32,
    rh: f32,
    bed_rim_only: bool,
) {
    let x0 = (rx.floor() as isize).max(0) as usize;
    let x1 = ((rx + rw).ceil() as isize).min(cw as isize - 1) as usize;
    let y0 = (ry.floor() as isize).max(0) as usize;
    let y1 = ((ry + rh).ceil() as isize).min(ch as isize - 1) as usize;
    for y in y0..=y1 {
        let v = (y as f32 + 0.5 - ry) / rh.max(1e-4);
        if !(0.0..=1.0).contains(&v) {
            continue;
        }
        for x in x0..=x1 {
            let u = (x as f32 + 0.5 - rx) / rw.max(1e-4);
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            if bed_rim_only {
                let rim_y = (49.0 + 126.0 * u * (1.0 - u)) / 100.0;
                if v < rim_y {
                    continue;
                }
            }
            let px = sample_rgba_bilinear_wh(
                tex,
                tw,
                th,
                u * (tw as f32 - 1.0),
                v * (th as f32 - 1.0),
            );
            let i = (y * cw + x) * 4;
            blend_premul(&mut canvas[i..i + 4], px[0], px[1], px[2], px[3]);
        }
    }
}

fn blit_prop(
    canvas: &mut [u8],
    cw: usize,
    ch: usize,
    prop: &CroppedProp,
    rx: f32,
    ry: f32,
    rw: f32,
    rh: f32,
    bed_rim_only: bool,
) {
    blit_premul_subpixel(
        canvas,
        cw,
        ch,
        &prop.rgba_premul,
        prop.width,
        prop.height,
        rx,
        ry,
        rw,
        rh,
        bed_rim_only,
    );
}

/// 在画面上绘制一枚清晰柔和的焦糖暖色光标指示圆环，直观展示进宝眼神/头部与抚摸跟随的鼠标位置。
fn draw_cursor_indicator(canvas: &mut [u8], cw: usize, ch: usize, cx: f32, cy: f32, petting: bool) {
    let outer_r = if petting { 13.0f32 } else { 9.5f32 };
    let x0 = ((cx - outer_r - 3.0).floor() as isize).max(0) as usize;
    let x1 = ((cx + outer_r + 3.0).ceil() as isize).min(cw as isize - 1) as usize;
    let y0 = ((cy - outer_r - 3.0).floor() as isize).max(0) as usize;
    let y1 = ((cy + outer_r + 3.0).ceil() as isize).min(ch as isize - 1) as usize;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let i = (y * cw + x) * 4;
            if d <= 4.2 {
                let a = ((4.2 - d).clamp(0.0, 1.0) * 235.0).round();
                let s = a / 255.0;
                let (r, g, b) = if petting {
                    (214.0, 128.0, 72.0)
                } else {
                    (78.0, 132.0, 186.0)
                };
                blend_premul(&mut canvas[i..i + 4], r * s, g * s, b * s, a);
            } else if (d - outer_r).abs() <= 1.5 {
                let a = ((1.5 - (d - outer_r).abs()).clamp(0.0, 1.0) * 195.0).round();
                let s = a / 255.0;
                let (r, g, b) = if petting {
                    (214.0, 128.0, 72.0)
                } else {
                    (78.0, 132.0, 186.0)
                };
                blend_premul(&mut canvas[i..i + 4], r * s, g * s, b * s, a);
            }
        }
    }
}

/// 渲染一帧标准桌面舞台画面（支持完整 900x360 全景或以 `cam_center_x` 为中心的特写镜头）。
fn render_stage_frame(
    stage: &StageEvaluator,
    canvas: &mut [u8],
    cw: usize,
    ch: usize,
    cam_left_x: f32,
    top_y_offset: f32,
    show_props: bool,
    cursor_stage: Option<([f64; 2], bool)>,
) {
    fill_studio_backdrop(canvas, cw, ch, 282.0 + top_y_offset);

    if show_props {
        draw_ellipse_shadow(canvas, cw, ch, 140.0 - cam_left_x, 280.0 + top_y_offset, 113.0, 9.0, 30.0);
        draw_ellipse_shadow(canvas, cw, ch, 452.0 - cam_left_x, 290.0 + top_y_offset, 52.0, 6.0, 26.0);
        draw_ellipse_shadow(
            canvas,
            cw,
            ch,
            stage.ball_x as f32 - cam_left_x,
            289.0 + top_y_offset,
            15.0,
            4.5,
            28.0,
        );
        blit_prop(
            canvas,
            cw,
            ch,
            &stage.atlas.props[0],
            17.0 - cam_left_x,
            186.0 + top_y_offset,
            246.0,
            100.0,
            false,
        );
        blit_prop(
            canvas,
            cw,
            ch,
            &stage.atlas.props[1],
            409.0 - cam_left_x,
            258.0 + top_y_offset,
            86.0,
            35.0,
            false,
        );
        blit_prop(
            canvas,
            cw,
            ch,
            &stage.atlas.props[2],
            stage.ball_x as f32 - 14.0 - cam_left_x,
            263.0 + top_y_offset,
            28.0,
            28.0,
            false,
        );
    } else {
        draw_ellipse_shadow(
            canvas,
            cw,
            ch,
            stage.behavior.x as f32 - cam_left_x,
            stage.behavior.y as f32 - 2.0 + top_y_offset,
            66.0,
            7.5,
            28.0,
        );
    }

    blit_premul_subpixel(
        canvas,
        cw,
        ch,
        &*stage.current_pixels,
        FRAME_SIZE,
        FRAME_SIZE,
        stage.behavior.x as f32 - 160.0 - cam_left_x,
        stage.behavior.y as f32 - 300.0 + top_y_offset,
        320.0,
        320.0,
        false,
    );

    if show_props && stage.behavior.x < 305.0 {
        blit_prop(
            canvas,
            cw,
            ch,
            &stage.atlas.props[0],
            17.0 - cam_left_x,
            186.0 + top_y_offset,
            246.0,
            100.0,
            true,
        );
    }

    if let Some((pt, is_pet)) = cursor_stage {
        draw_cursor_indicator(
            canvas,
            cw,
            ch,
            pt[0] as f32 - cam_left_x,
            pt[1] as f32 + top_y_offset,
            is_pet,
        );
    }
}

/// 渲染贴边探头模式帧（复刻 `PeekTransform` 屏幕右边缘旋转探头与边框投影）。
fn render_edge_peek_frame(
    stage: &StageEvaluator,
    canvas: &mut [u8],
    cw: usize,
    ch: usize,
    lean: f32,
    win_cursor: Option<([f32; 2], bool)>,
) {
    fill_studio_backdrop(canvas, cw, ch, ch as f32 + 50.0);
    // 右侧深色显示器边框示意条（宽 10px），直观看出从屏幕边缘探出小脑袋的效果
    let bezel_w = 10usize;
    for y in 0..ch {
        for x in (cw - bezel_w)..cw {
            let i = (y * cw + x) * 4;
            canvas[i] = 44;
            canvas[i + 1] = 42;
            canvas[i + 2] = 40;
            canvas[i + 3] = 255;
        }
    }

    let stage_w = (cw - bezel_w) as f32;
    let stage_h = ch as f32;
    let tf = PeekTransform::new(
        EdgeDock::Right,
        stage_w,
        stage_h,
        Some(stage_h * 0.56),
        lean,
        stage.life_time as f32,
    );

    for y in 0..ch {
        for x in 0..(cw - bezel_w) {
            let (u, v) = tf.window_to_uv(x as f32 + 0.5, y as f32 + 0.5);
            if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                let px = sample_rgba_bilinear_wh(
                    &*stage.current_pixels,
                    FRAME_SIZE,
                    FRAME_SIZE,
                    u * (FRAME_SIZE as f32 - 1.0),
                    v * (FRAME_SIZE as f32 - 1.0),
                );
                let i = (y * cw + x) * 4;
                blend_premul(&mut canvas[i..i + 4], px[0], px[1], px[2], px[3]);
            }
        }
    }

    if let Some(([wx, wy], is_pet)) = win_cursor {
        draw_cursor_indicator(canvas, cw, ch, wx, wy, is_pet);
    }
}

fn settle_to(stage: &mut StageEvaluator, act: Activity) {
    stage.behavior.automatic = false;
    stage.behavior.request(act);
    for _ in 0..8000 {
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == act {
            break;
        }
        stage.step_frame(DT, None, false);
    }
    assert_eq!(stage.behavior.current, act);
}

fn find_ffmpeg() -> String {
    if let Ok(explicit) = std::env::var("FFMPEG_PATH") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            return trimmed.to_string();
        }
    }
    if Command::new("ffmpeg").arg("-version").output().is_ok() {
        return "ffmpeg".to_string();
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let winget_link = PathBuf::from(&local_app_data)
            .join("Microsoft")
            .join("WinGet")
            .join("Links")
            .join("ffmpeg.exe");
        if winget_link.is_file() {
            return winget_link.to_string_lossy().into_owned();
        }
        let packages_dir = PathBuf::from(&local_app_data)
            .join("Microsoft")
            .join("WinGet")
            .join("Packages");
        if let Ok(entries) = std::fs::read_dir(&packages_dir) {
            for entry in entries.flatten() {
                if !entry
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("ffmpeg")
                {
                    continue;
                }
                if let Ok(sub_entries) = std::fs::read_dir(entry.path()) {
                    for sub in sub_entries.flatten() {
                        let cand = sub.path().join("bin").join("ffmpeg.exe");
                        if cand.is_file() {
                            return cand.to_string_lossy().into_owned();
                        }
                    }
                }
            }
        }
    }
    panic!("未找到 ffmpeg，请安装至 PATH 或设置环境变量 FFMPEG_PATH");
}

fn main() {
    let ffmpeg = find_ffmpeg();
    let paths = AssetPaths::discover().expect("未找到进宝动作资产目录");
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("dist")
        .join("action-previews");
    std::fs::create_dir_all(&out_dir).expect("创建预览视频目录失败");

    let cw_full = 900usize;
    let ch_full = 360usize;
    let mut canvas = vec![0u8; cw_full * ch_full * 4];
    let mut generated_files: Vec<PathBuf> = Vec::new();

    // ==================== 01. 正面端坐 + 单次柔和慢眨眼 + 安静停顿 ====================
    {
        let out = out_dir.join("01-正面端坐与慢眨眼.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        settle_to(&mut stage, Activity::FrontSit);
        // 推进到眨眼前 2.2s (t = 15.8s)，完整展示：安静端坐 -> 一次慢眨眼 -> 安静端坐停顿（共 7.5s）
        while stage.behavior.pose_time().rem_euclid(24.0) < 15.8 {
            stage.step_frame(DT, None, false);
        }
        for _ in 0..(FPS * 7 + 30) {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 02. 2.5D 跟随鼠标摇头与蓝宝石眼珠转动 ====================
    {
        let out = out_dir.join("02-鼠标跟随摇头与转眼.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        settle_to(&mut stage, Activity::FrontSit);
        let cx = stage.behavior.x;
        let cy = stage.behavior.y - 140.0;
        let total = (FPS * 12) as usize; // 12s: 右看 -> 左看 -> 上看 -> 360°环绕 -> 停住静止 -> 自动柔和收回目光
        for i in 0..total {
            let t = i as f64 / FPS as f64;
            let pt = if t < 1.6 {
                [cx + 260.0, cy - 10.0]
            } else if t < 3.2 {
                [cx - 260.0, cy - 10.0]
            } else if t < 4.5 {
                [cx, cy - 115.0]
            } else if t < 7.2 {
                let u = (t - 4.5) / 2.7 * std::f64::consts::TAU;
                [cx + 240.0 * u.cos(), cy + 95.0 * u.sin()]
            } else {
                // 7.2s 起鼠标完全静止，展示停留注视 -> 3.2s 后柔和收回目光归中
                [cx + 220.0, cy - 55.0]
            };
            stage.step_frame(DT, Some(pt), false);
            render_stage_frame(
                &stage,
                &mut canvas,
                cw_full,
                ch_full,
                0.0,
                42.0,
                true,
                Some((pt, false)),
            );
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 03. 无点击摸头眯眼与顺背回弹 ====================
    {
        let out = out_dir.join("03-无点击摸头与顺背享受.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        settle_to(&mut stage, Activity::FrontSit);
        let face = stage.atlas.clips["frontsit"].frames[0].landmark.face;
        let head_center = [
            stage.behavior.x - 160.0 + face[0] as f64 * 1.25,
            stage.behavior.y - 300.0 + (face[1] as f64 - 10.0) * 1.25,
        ];
        let total = (FPS * 9) as usize;
        for i in 0..total {
            let t = i as f64 / FPS as f64;
            let cursor = if t < 0.8 {
                None
            } else if t < 4.6 {
                Some([
                    head_center[0] + 14.0 * ((t - 0.8) * 3.4).sin(),
                    head_center[1] + 3.0 * ((t - 0.8) * 1.7).cos(),
                ])
            } else if t < 6.8 {
                Some([
                    stage.behavior.x + 22.0 + 12.0 * ((t - 4.6) * 3.0).sin(),
                    stage.behavior.y - 82.0,
                ])
            } else {
                None
            };
            stage.step_frame(DT, cursor, false);
            render_stage_frame(
                &stage,
                &mut canvas,
                cw_full,
                ch_full,
                0.0,
                42.0,
                true,
                cursor.map(|p| (p, stage.petting.engaged)),
            );
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 04. 睡醒原地伸懒腰 + 端坐停顿（零多余走动） ====================
    {
        let out = out_dir.join("04-睡醒原地伸懒腰与停顿.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(77, Personality::Gentle));
        settle_to(&mut stage, Activity::GroundSleep);
        // 先安静睡 1.2s，然后触发原地伸懒腰，完整录制到端坐停顿 2.5s
        for _ in 0..(FPS as usize + 12) {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        stage.behavior.request_gesture(true);
        let mut rest_after = 0usize;
        while rest_after < (FPS as usize * 2 + 30) {
            stage.step_frame(DT, None, false);
            if stage.behavior.phase == Phase::Rest {
                rest_after += 1;
            }
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 05. 原地舔爪洗脸 + 直接回到端坐停顿（不无故站起） ====================
    {
        let out = out_dir.join("05-原地舔爪洗脸与停顿.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(77, Personality::Gentle));
        settle_to(&mut stage, Activity::FrontSit);
        for _ in 0..60 {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        stage.behavior.request_gesture(false);
        let mut rest_after = 0usize;
        while rest_after < 150 {
            stage.step_frame(DT, None, false);
            if stage.behavior.phase == Phase::Rest {
                rest_after += 1;
            }
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 06. 单段悠闲散步 + 驻足环顾 + 落座安静停顿 ====================
    {
        let out = out_dir.join("06-单段悠闲散步与停顿.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(12, Personality::Gentle));
        settle_to(&mut stage, Activity::Eat); // 从猫碗旁 (x=360) 出发向右单段散步
        for _ in 0..60 {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        stage.behavior.request(Activity::Stroll);
        let mut rest_after = 0usize;
        while rest_after < 150 {
            stage.step_frame(DT, None, false);
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Stroll {
                rest_after += 1;
            }
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 07. 向左转身走回猫窝 + 蜷缩熟睡微呼吸 ====================
    {
        let out = out_dir.join("07-向左走回猫窝与熟睡呼吸.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        settle_to(&mut stage, Activity::FrontSit); // x=500 -> 转身向左走回 x=140 猫窝
        for _ in 0..45 {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        stage.behavior.request(Activity::BedSleep);
        let mut sleep_frames = 0usize;
        while sleep_frames < (FPS as usize * 5) {
            stage.step_frame(DT, None, false);
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::BedSleep {
                sleep_frames += 1;
            }
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 08. 猫碗旁单次低头吃猫粮 + 细嚼点头 + 抬头安静停顿 ====================
    {
        let out = out_dir.join("08-单次低头吃猫粮与停顿.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        settle_to(&mut stage, Activity::Eat);
        while stage.behavior.pose_time().rem_euclid(36.0) < 1.3 {
            stage.step_frame(DT, None, false);
        }
        for _ in 0..(FPS * 9 + 30) {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 09. 单次伸爪轻拨绿毛线球 + 收爪安静停顿 ====================
    {
        let out = out_dir.join("09-单次伸爪拨毛线球与停顿.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        settle_to(&mut stage, Activity::Play);
        while stage.behavior.pose_time().rem_euclid(38.0) < 1.3 {
            stage.step_frame(DT, None, false);
        }
        for _ in 0..(FPS * 8) {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 10. 单次翻肚皮露肉垫 + 仰躺撒娇 + 翻回正姿安静停顿 ====================
    {
        let out = out_dir.join("10-单次翻肚皮露肉垫与停顿.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        settle_to(&mut stage, Activity::Roll);
        while stage.behavior.pose_time().rem_euclid(36.0) < 1.1 {
            stage.step_frame(DT, None, false);
        }
        for _ in 0..(FPS * 10) {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 11. 揣起小手安静趴卧陪伴 (Crouch) + 鼠标注视微动 ====================
    {
        let out = out_dir.join("11-揣手手安静趴卧陪伴.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        stage.behavior.set_compact_mode(true);
        settle_to(&mut stage, Activity::Eat);
        stage.behavior.set_compact_mode(false);
        settle_to(&mut stage, Activity::Play); // x=660
        for _ in 0..45 {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        // 切换至揣手趴卧并展示安静陪伴与轻微视线跟随
        stage.behavior.request(Activity::Crouch);
        let mut rest_frames = 0usize;
        while rest_frames < (FPS as usize * 5) {
            let cur = if rest_frames > 45 && rest_frames < 210 {
                let u = (rest_frames - 45) as f64 / 165.0 * std::f64::consts::PI;
                Some([
                    stage.behavior.x - 220.0 * u.cos(),
                    stage.behavior.y - 120.0 - 40.0 * u.sin(),
                ])
            } else {
                None
            };
            stage.step_frame(DT, cur, false);
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Crouch {
                rest_frames += 1;
            }
            render_stage_frame(
                &stage,
                &mut canvas,
                cw_full,
                ch_full,
                0.0,
                42.0,
                true,
                cur.map(|p| (p, false)),
            );
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 12. 屏幕边缘贴边探头（眼神跟随远端鼠标 + 靠近探出摸头眯眼） ====================
    {
        let out = out_dir.join("12-屏幕边缘贴边探头交互.mp4");
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        stage.behavior.set_edge_peek(true);
        let stage_w = (cw_full - 10) as f32;
        let stage_h = ch_full as f32;
        let mut lean = 0.0f32;
        let total = (FPS * 9) as usize;
        for i in 0..total {
            let t = i as f64 / FPS as f64;
            let (win_pt, near_head) = if t < 4.5 {
                let u = t / 4.5 * std::f64::consts::TAU;
                (
                    [
                        420.0 + 180.0 * u.cos() as f32,
                        180.0 + 110.0 * u.sin() as f32,
                    ],
                    false,
                )
            } else if t < 7.5 {
                let tf_tmp = PeekTransform::new(
                    EdgeDock::Right,
                    stage_w,
                    stage_h,
                    Some(stage_h * 0.56),
                    lean,
                    stage.life_time as f32,
                );
                let p = tf_tmp.uv_to_window(0.504 + 0.08 * ((t - 4.5) * 3.5).sin() as f32, 0.43);
                ([p.x, p.y], true)
            } else {
                ([320.0, 180.0], false)
            };

            let target_lean = if near_head { 1.0f32 } else { 0.0f32 };
            lean += (target_lean - lean) * (1.0 - (-DT as f32 * 10.0).exp());

            let tf_gaze = PeekTransform::new(
                EdgeDock::Right,
                stage_w,
                stage_h,
                Some(stage_h * 0.56),
                lean,
                0.0,
            );
            let spt_gaze = tf_gaze.window_to_stage(
                win_pt[0],
                win_pt[1],
                stage.behavior.x,
                stage.behavior.y,
            );
            stage.gaze_cursor = Some(spt_gaze);

            let cursor_stage = if near_head {
                let tf_pet = PeekTransform::new(
                    EdgeDock::Right,
                    stage_w,
                    stage_h,
                    Some(stage_h * 0.56),
                    lean,
                    stage.life_time as f32,
                );
                Some(tf_pet.window_to_stage(
                    win_pt[0],
                    win_pt[1],
                    stage.behavior.x,
                    stage.behavior.y,
                ))
            } else {
                None
            };

            stage.step_frame(DT, cursor_stage, false);
            render_edge_peek_frame(
                &stage,
                &mut canvas,
                cw_full,
                ch_full,
                lean,
                Some((win_pt, stage.petting.engaged)),
            );
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // ==================== 13~14. v1 正面端坐单次原动图（原生帧间隔清晰播放一遍 + 安静停顿） ====================
    let new_sitting_demos: [(usize, &str, SittingAction); 2] = [
        (13, "13-原动图-眯眼蹭蹭撒娇与停顿.mp4", SittingAction::PetHead),
        (14, "14-原动图-温柔慢眨蓝眼睛与停顿.mp4", SittingAction::Blink),
    ];

    for (_idx, filename, sa) in new_sitting_demos {
        let out = out_dir.join(filename);
        let mut enc = Mp4Encoder::create(&ffmpeg, &out, cw_full, ch_full);
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(47, Personality::Gentle));
        settle_to(&mut stage, Activity::FrontSit);

        // 先安静端坐 0.8s，随后触发一次新动作，完整录制 RIFE 入场桥接 -> 动作单次播放 -> 出场回正 -> 2.0s 安静陪伴停顿
        for _ in 0..48 {
            stage.step_frame(DT, None, false);
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        stage.behavior.request_sitting_action(sa);
        let mut rest_after = 0usize;
        while rest_after < (FPS as usize * 2) {
            stage.step_frame(DT, None, false);
            if stage.behavior.phase == Phase::Rest {
                rest_after += 1;
            }
            render_stage_frame(&stage, &mut canvas, cw_full, ch_full, 0.0, 42.0, true, None);
            enc.write_frame(&canvas);
        }
        let n = enc.finish();
        println!("[OK] {:?} ({n} frames)", out.file_name().unwrap());
        generated_files.push(out);
    }

    // 清理旧版 12 动作总览文件名（若存在），统一生成最新全套 20 动作总览合集 MP4
    let legacy_showcase = out_dir.join("00-进宝全套12个动作合集总览.mp4");
    let _ = std::fs::remove_file(&legacy_showcase);

    // ==================== 00. 合并生成无损拼接全套 20 动作总览合集 MP4 ====================
    let concat_list = out_dir.join("concat_list.txt");
    let mut list_body = String::new();
    for f in &generated_files {
        let escaped = f.to_string_lossy().replace('\\', "/");
        list_body.push_str(&format!("file '{escaped}'\n"));
    }
    std::fs::write(&concat_list, list_body).expect("写入 concat_list 失败");
    let showcase = out_dir.join("00-进宝全套20个动作合集总览.mp4");
    let st = Command::new(&ffmpeg)
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
        ])
        .arg(&concat_list)
        .args(["-c", "copy", "-movflags", "+faststart"])
        .arg(&showcase)
        .status()
        .expect("执行 ffmpeg 拼接总览视频失败");
    assert!(st.success(), "拼接总览视频失败");
    let _ = std::fs::remove_file(&concat_list);
    println!("[ALL DONE] 总览视频已生成: {}", showcase.display());
}
