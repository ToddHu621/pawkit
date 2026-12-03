use super::*;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn unique_temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "pawkit-jb6-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn frame_lru_cache_stays_bounded_across_clips_and_orientations() {
    let paths = AssetPaths::discover().expect("discover assets");
    let atlas = Jb6Atlas::load(&paths).expect("load atlas");
    assert_eq!(
        atlas.frame_cache.lock().unwrap().len(),
        0,
        "加载图集时不应预解码任何画格像素"
    );

    let mut sampled = 0usize;
    for clip_name in [
        "frontsit",
        "walk",
        "sleep",
        "stretch",
        "groom",
        "pet-head",
        "play",
        "roll",
    ] {
        let count = atlas.clips[clip_name].frame_count();
        for flip in [false, true] {
            for idx in 0..count {
                let frame = atlas.key_frame(clip_name, idx, flip);
                let expected_name = if flip {
                    format!("{clip_name}-left")
                } else {
                    clip_name.to_string()
                };
                assert_eq!(
                    frame.pose.as_ref().map(|p| p.name.as_str()),
                    Some(expected_name.as_str())
                );
                assert_eq!(frame.pose.as_ref().map(|p| p.position), Some(idx as f64));
                sampled += 1;
                let cache_len = atlas.frame_cache.lock().unwrap().len();
                assert!(
                    cache_len <= FRAME_CACHE_CAPACITY,
                    "LRU 缓存不应超过 {FRAME_CACHE_CAPACITY}，实际 {cache_len}"
                );
            }
        }
    }
    assert!(sampled > 40, "应采样超过 40 个画格，实际 {sampled}");
    assert_eq!(atlas.frame_cache.lock().unwrap().len(), FRAME_CACHE_CAPACITY);

    // 验证 pet-head 的懒拼接端点与镜像一致性
    assert_eq!(atlas.clips["pet-head"].frame_count(), 12);
    let front0 = atlas.key_frame("frontsit", 0, false);
    let nuzzle0 = atlas.key_frame("pet-head", 0, false);
    let nuzzle11 = atlas.key_frame("pet-head", 11, false);
    assert_eq!(nuzzle0.pixels, front0.pixels);
    assert_eq!(nuzzle11.pixels, front0.pixels);
    assert_eq!(
        nuzzle0.pose.as_ref(),
        Some(&PoseRef {
            name: "pet-head".into(),
            position: 0.0,
        })
    );
    let nuzzle0_left = atlas.key_frame("pet-head", 0, true);
    let mut expected_flip = Box::new([0u8; FRAME_BYTES]);
    Jb6Atlas::mirror_pixels(&nuzzle0.pixels, &mut expected_flip);
    assert_eq!(nuzzle0_left.pixels, expected_flip);
    assert_eq!(nuzzle0_left.landmark, nuzzle0.landmark.mirrored());
}

#[test]
fn breath_cache_stays_bounded_and_evicts_inactive_mode() {
    let paths = AssetPaths::discover().expect("discover assets");
    let mut atlas = Jb6Atlas::load(&paths).expect("load atlas");
    let sleep_f = atlas.key_frame("sleep", 0, false);
    let crouch_f = atlas.key_frame("crouch", 0, false);

    for i in 0..48 {
        let t = i as f64 * 0.1;
        let _ = atlas.breathe(&sleep_f, t);
        assert!(
            atlas.breath_cache.len() <= BREATH_CACHE_CAPACITY,
            "sleep 呼吸缓存超限: {}",
            atlas.breath_cache.len()
        );
    }
    assert!(atlas.breath_cache.len() > 0);
    assert!(atlas
        .breath_cache
        .entries
        .iter()
        .all(|((is_crouch, _), _)| !*is_crouch));

    for i in 0..48 {
        let t = i as f64 * 0.12;
        let _ = atlas.breathe_crouch(&crouch_f, t);
        assert!(
            atlas.breath_cache.len() <= BREATH_CACHE_CAPACITY,
            "crouch 呼吸缓存超限: {}",
            atlas.breath_cache.len()
        );
    }
    assert!(atlas.breath_cache.len() > 0);
    assert!(atlas
        .breath_cache
        .entries
        .iter()
        .all(|((is_crouch, _), _)| *is_crouch));

    // 切回 sleep 模式时应立刻清理 crouch 缓存项
    let _ = atlas.breathe(&sleep_f, 2.4);
    assert!(atlas.breath_cache.len() <= BREATH_CACHE_CAPACITY);
    assert!(atlas
        .breath_cache
        .entries
        .iter()
        .all(|((is_crouch, _), _)| !*is_crouch));
}

#[test]
fn oversized_edge_peek_and_props_downscale_preserving_aspect_and_hit_testing() {
    let dir = unique_temp_dir("downscale");

    // 1. Oversized EdgePeekSprite: 1000x600 canvas with 800x400 opaque content -> 384x192
    let peek_path = dir.join("edge-peek-test.png");
    let mut peek_img = image::RgbaImage::from_pixel(1000, 600, image::Rgba([0, 0, 0, 0]));
    for y in 100..500 {
        for x in 100..900 {
            peek_img.put_pixel(x, y, image::Rgba([220, 180, 140, 255]));
        }
    }
    peek_img.save(&peek_path).expect("save peek png");
    std::fs::write(
        peek_path.with_extension("eyes.json"),
        r#"[[0.35, 0.45, 0.04, 0.04, 0.0], [0.65, 0.45, 0.04, 0.04, 0.0]]"#,
    )
    .expect("save eyes json");

    let peek = EdgePeekSprite::load(&peek_path).expect("load oversized edge peek");
    assert_eq!(peek.image.width, 384);
    assert_eq!(peek.image.height, 192);
    assert!(peek.image.hit(0.5, 0.5));
    assert!(peek.eyes.is_some());
    assert!(peek.mask.hit(0.5, 0.5, 0));

    // 2. Oversized 2x2 props sheet (1200x1200, each cell 600x600) with 3 distinct aspect ratios
    let props_path = dir.join("props-test.png");
    let mut sheet = image::RgbaImage::from_pixel(1200, 1200, image::Rgba([0, 0, 0, 0]));
    // Cell 0 (top-left): 500x250 opaque rect -> ~256x131 after 5px pad
    for y in 175..425 {
        for x in 50..550 {
            sheet.put_pixel(x, y, image::Rgba([200, 100, 90, 255]));
        }
    }
    // Cell 1 (top-right): 300x500 opaque rect -> ~156x256
    for y in 50..550 {
        for x in 750..1050 {
            sheet.put_pixel(x, y, image::Rgba([90, 200, 120, 255]));
        }
    }
    // Cell 2 (bottom-left): 400x400 opaque rect -> 256x256
    for y in 700..1100 {
        for x in 100..500 {
            sheet.put_pixel(x, y, image::Rgba([80, 140, 220, 255]));
        }
    }
    sheet.save(&props_path).expect("save props sheet");

    let props = Jb6Atlas::load_props(&props_path).expect("load oversized props");
    for prop in &props {
        assert!(prop.width.max(prop.height) <= PROP_MAX_DIM as usize);
        assert!(prop.hit(0.5, 0.5));
    }
    assert_eq!(props[0].width, 256);
    assert!((props[0].height as f32 / props[0].width as f32 - 260.0 / 510.0).abs() < 0.02);
    assert_eq!(props[1].height, 256);
    assert!((props[1].width as f32 / props[1].height as f32 - 310.0 / 510.0).abs() < 0.02);
    assert_eq!((props[2].width, props[2].height), (256, 256));

    // 3. Oversized single prop (600x300) -> 256x128
    let single_path = dir.join("single-prop.png");
    let single_img = image::RgbaImage::from_pixel(600, 300, image::Rgba([120, 180, 240, 255]));
    single_img.save(&single_path).expect("save single prop");
    let single = Jb6Atlas::load_single_prop(&single_path).expect("load oversized single prop");
    assert_eq!((single.width, single.height), (256, 128));
    assert!(single.hit(0.5, 0.5));

    let _ = std::fs::remove_dir_all(&dir);

    // 4. Verify real discovered assets are bounded too
    let paths = AssetPaths::discover().expect("discover assets");
    let atlas = Jb6Atlas::load(&paths).expect("load real atlas");
    for prop in &atlas.props {
        assert!(prop.width.max(prop.height) <= PROP_MAX_DIM as usize);
    }
    for dock in [EdgeDock::Left, EdgeDock::Bottom] {
        if let Some(sprite) = atlas.edge_peek_sprite(dock) {
            assert!(sprite.image.width.max(sprite.image.height) <= EDGE_PEEK_MAX_DIM as usize);
        }
    }
}

fn build_minimal_test_gif(frame_count: usize) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"GIF89a");
    // Logical screen: 1x1, Global Color Table flag=1, 4 entries (size field = 1)
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.push(0x81);
    out.push(0x00);
    out.push(0x00);
    // 4-color RGB global palette (non-neutral colors so background keying preserves pixels)
    out.extend_from_slice(&[
        0, 0, 0,
        200, 80, 40,
        40, 120, 220,
        60, 180, 90,
    ]);

    for frame_idx in 0..frame_count {
        // Graphic Control Extension: 100ms delay (10 cs), disposal 0, no transparency
        out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 10, 0, 0, 0]);
        // Image Descriptor: 1x1 at (0, 0), no local palette, non-interlaced
        out.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0x00]);
        // Image Data: LZW minimum code size = 2
        out.push(2);
        let color_idx = ((frame_idx % 3) + 1) as u8;
        let encoded = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, 2)
            .encode(&[color_idx])
            .expect("encode minimal gif frame");
        assert!(encoded.len() < 255);
        out.push(encoded.len() as u8);
        out.extend_from_slice(&encoded);
        out.push(0x00);
    }
    out.push(0x3B);
    out
}

#[test]
fn custom_gif_budget_loads_valid_clip_and_enforces_frame_memory_and_file_limits() {
    let dir = unique_temp_dir("gif-budget");
    let landmarks = Arc::new(LandmarkBook::default());

    let short_path = dir.join("short-wave.gif");
    std::fs::write(&short_path, build_minimal_test_gif(3)).expect("write short gif");

    let (clip, decoded_bytes) = Jb6Atlas::load_gif_clip_with_budget(
        &short_path,
        "short-wave",
        landmarks.as_ref(),
        10,
        4 * FRAME_BYTES,
    )
    .expect("short valid GIF should load cleanly");
    assert_eq!(clip.frame_count(), 3);
    assert_eq!(decoded_bytes, 3 * FRAME_BYTES);

    let pub_clip =
        Jb6Atlas::load_gif_clip(&short_path, "short-wave", landmarks.as_ref())
            .expect("public load_gif_clip should remain compatible");
    assert_eq!(pub_clip.frame_count(), 3);

    // 超过单动图帧数上限时应直接拒绝，避免无界解码
    let many_frames_path = dir.join("five-frames.gif");
    std::fs::write(&many_frames_path, build_minimal_test_gif(5))
        .expect("write five-frame gif");
    let frame_err = Jb6Atlas::load_gif_clip_with_budget(
        &many_frames_path,
        "five-frames",
        landmarks.as_ref(),
        3,
        MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES,
    )
    .err()
    .expect("GIF exceeding max_frames must be rejected");
    assert!(
        frame_err.contains("帧数超过上限"),
        "unexpected frame limit error: {frame_err}"
    );

    // 超过剩余解码内存预算时应直接拒绝
    let mem_err = Jb6Atlas::load_gif_clip_with_budget(
        &short_path,
        "short-wave",
        landmarks.as_ref(),
        10,
        2 * FRAME_BYTES,
    )
    .err()
    .expect("GIF exceeding remaining_decoded_bytes must be rejected");
    assert!(
        mem_err.contains("超过剩余预算"),
        "unexpected memory budget error: {mem_err}"
    );

    // 超过输入文件大小上限（16 MiB）应在 read 前即被拒绝
    let oversized_path = dir.join("a-oversized.gif");
    let oversized_file = std::fs::File::create(&oversized_path).expect("create oversized gif");
    oversized_file
        .set_len(MAX_CUSTOM_GIF_FILE_BYTES + 1)
        .expect("set oversized gif length");
    drop(oversized_file);
    let size_err = Jb6Atlas::load_gif_clip(&oversized_path, "a-oversized", landmarks.as_ref())
        .err()
        .expect("GIF exceeding MAX_CUSTOM_GIF_FILE_BYTES must be rejected");
    assert!(
        size_err.contains("文件大小") && size_err.contains("超过上限"),
        "unexpected file size error: {size_err}"
    );

    // 目录加载时应跳过超限动图并正常加载其余合法自定义动图
    let mut clips = HashMap::new();
    Jb6Atlas::load_custom_gifs_from_dir(&dir, &landmarks, &mut clips);
    assert!(!clips.contains_key("a-oversized"));
    assert!(clips.contains_key("short-wave"));
    assert!(clips.contains_key("five-frames"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn webp_and_png_fallback_and_magic_byte_decoding() {
    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let dir = unique_temp_dir("webp-fallback");
    let _guard = TempDirGuard(dir.clone());
    let keys_dir = dir.join("keys");
    std::fs::create_dir_all(&keys_dir).expect("create keys dir");
    let landmarks = Arc::new(LandmarkBook::default());

    // (a) .webp 关键帧 + (b) 同片段内 .png 回退关键帧
    let webp_frame =
        image::RgbaImage::from_pixel(FRAME_SIZE as u32, FRAME_SIZE as u32, image::Rgba([40, 120, 200, 255]));
    let png_frame =
        image::RgbaImage::from_pixel(FRAME_SIZE as u32, FRAME_SIZE as u32, image::Rgba([210, 90, 50, 255]));
    let frame0_webp = keys_dir.join("walk-00.webp");
    let frame0_png_shadow = keys_dir.join("walk-00.png");
    let frame1_png = keys_dir.join("walk-01.png");
    webp_frame
        .save_with_format(&frame0_webp, image::ImageFormat::WebP)
        .expect("save walk-00.webp");
    // 同 stem 同时存在 .webp 和 .png 时优先选中 .webp
    png_frame
        .save_with_format(&frame0_png_shadow, image::ImageFormat::Png)
        .expect("save shadow walk-00.png");
    png_frame
        .save_with_format(&frame1_png, image::ImageFormat::Png)
        .expect("save walk-01.png");

    assert_eq!(resolve_key_image_path(&keys_dir, "walk-00"), frame0_webp);
    assert_eq!(resolve_key_image_path(&keys_dir, "walk-01"), frame1_png);

    let mixed_clip =
        Jb6Atlas::load_key_clip(&keys_dir, "walk", 2, vec![100, 100], &landmarks)
            .expect("load mixed webp/png clip");
    let decoded0 = mixed_clip.decode_right(0, &landmarks);
    let decoded1 = mixed_clip.decode_right(1, &landmarks);
    assert_eq!(&decoded0.pixels[0..4], [40, 120, 200, 255].as_slice());
    assert_eq!(&decoded1.pixels[0..4], [210, 90, 50, 255].as_slice());

    // (c) 将 .webp 文件复制到 .png 文件名下仍可通过魔数嗅探正常解码
    let disguised_frame_png = keys_dir.join("disguised-00.png");
    std::fs::copy(&frame0_webp, &disguised_frame_png)
        .expect("copy webp keyframe to .png filename");
    let disguised_clip =
        Jb6Atlas::load_key_clip(&keys_dir, "disguised", 1, vec![100], &landmarks)
            .expect("load webp bytes saved with .png extension");
    let decoded_disguised = disguised_clip.decode_right(0, &landmarks);
    assert_eq!(
        &decoded_disguised.pixels[0..4],
        [40, 120, 200, 255].as_slice()
    );

    // props.webp / props.png / 复制为 .png 文件名的 WebP props 图集
    let mut sheet = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 0, 0, 0]));
    for y in 10..50 {
        for x in 10..50 {
            sheet.put_pixel(x, y, image::Rgba([200, 100, 90, 255]));
            sheet.put_pixel(x + 64, y, image::Rgba([90, 200, 120, 255]));
            sheet.put_pixel(x, y + 64, image::Rgba([80, 140, 220, 255]));
        }
    }
    let props_webp = dir.join("props.webp");
    let props_png = dir.join("props-legacy.png");
    let props_disguised_png = dir.join("props.png");
    sheet
        .save_with_format(&props_webp, image::ImageFormat::WebP)
        .expect("save props.webp");
    sheet
        .save_with_format(&props_png, image::ImageFormat::Png)
        .expect("save props-legacy.png");
    std::fs::copy(&props_webp, &props_disguised_png)
        .expect("copy props.webp to props.png");

    for path in [&props_webp, &props_png, &props_disguised_png] {
        let props = Jb6Atlas::load_props(path).expect("load props sheet");
        for prop in &props {
            assert!(prop.hit(0.5, 0.5));
        }
    }

    // water_bowl 独立道具与 edge-peek 精灵的 .webp / 魔数嗅探 .png 解码
    let bowl_img = image::RgbaImage::from_pixel(64, 64, image::Rgba([120, 180, 240, 255]));
    let bowl_webp = dir.join("water_bowl.webp");
    let bowl_disguised_png = dir.join("water_bowl.png");
    bowl_img
        .save_with_format(&bowl_webp, image::ImageFormat::WebP)
        .expect("save water_bowl.webp");
    std::fs::copy(&bowl_webp, &bowl_disguised_png)
        .expect("copy water_bowl.webp to water_bowl.png");
    assert!(Jb6Atlas::load_single_prop(&bowl_webp).expect("load webp water_bowl").hit(0.5, 0.5));
    assert!(Jb6Atlas::load_single_prop(&bowl_disguised_png)
        .expect("load disguised png water_bowl")
        .hit(0.5, 0.5));

    let mut peek_img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
    for y in 16..48 {
        for x in 16..48 {
            peek_img.put_pixel(x, y, image::Rgba([180, 140, 100, 255]));
        }
    }
    let peek_webp = keys_dir.join("edge-peek-left.webp");
    let peek_disguised_png = keys_dir.join("edge-peek-bottom.png");
    peek_img
        .save_with_format(&peek_webp, image::ImageFormat::WebP)
        .expect("save edge-peek-left.webp");
    std::fs::copy(&peek_webp, &peek_disguised_png)
        .expect("copy edge-peek-left.webp to edge-peek-bottom.png");
    assert_eq!(resolve_key_image_path(&keys_dir, "edge-peek-left"), peek_webp);
    assert_eq!(
        resolve_key_image_path(&keys_dir, "edge-peek-bottom"),
        peek_disguised_png
    );
    assert!(EdgePeekSprite::load(&peek_webp)
        .expect("load webp edge-peek")
        .image
        .hit(0.5, 0.5));
    assert!(EdgePeekSprite::load(&peek_disguised_png)
        .expect("load disguised png edge-peek")
        .image
        .hit(0.5, 0.5));
}

mod rail_corner_contact {
    use super::StrideWarp;
    use crate::window_perch::WallAngle;

    #[test]
    fn forepaws_can_stand_on_top_while_hind_paws_still_touch_the_side() {
        let bend = StrideWarp::new(WallAngle(23), Some(0));
        let [x, y] = bend.foot;
        let (fore, fore_y) = bend.source(bend.framing.fit(x + 36.), bend.framing.fit(y));
        let (rear, rear_y) = bend.source(bend.framing.fit(x), bend.framing.fit(y + 36.));
        assert!((fore - 163.5).abs() < 0.1 && (rear - 91.5).abs() < 0.1);
        assert!((fore_y - 238.).abs() < 0.1 && (rear_y - 238.).abs() < 0.1);
        for landmark in [[153., 156.], [107., 176.], [163.5, 238.], [91.5, 238.]] {
            let [px, py] = bend.project(landmark[0], landmark[1]);
            let (sx, sy) = bend.source(px, py);
            assert!((landmark[0] - sx).hypot(landmark[1] - sy) < 1.0);
        }
    }
}
