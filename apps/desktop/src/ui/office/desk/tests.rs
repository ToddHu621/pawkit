use super::kinematics::{office_key, reach_targets, PawPose};
use super::*;
use crate::shell::office_input::ActiveKey;
use eframe::egui::Shape;
use std::collections::HashSet;

fn bounds(w: f32, h: f32) -> Rect { Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h)) }

fn uploaded_color_image(output: &egui::FullOutput, texture: egui::TextureId) -> &ColorImage {
    let (_, delta) = output.textures_delta.set.iter().find(|(id, _)| *id == texture).unwrap();
    let egui::ImageData::Color(image) = &delta.image else {
        panic!("office artwork should upload as a color texture");
    };
    image.as_ref()
}

fn bow_progress_for_step(step: usize) -> f32 {
    (1..=100).map(|i| i as f32 / 100.0)
        .find(|&progress| (crate::pet::office::BOW_STEPS as f32 * crate::ui::motion::smoothstep(progress)).round() as usize == step)
        .unwrap()
}

#[test]
fn office_petpack_uses_authored_head_frames_and_paw_pixels_after_switching() {
    use crate::config::AssetPaths;
    use crate::pet::behavior::Behavior;
    use crate::pet::jb6_book::Jb6Atlas;
    use crate::pet::office::BOW_STEPS;
    use crate::app::petpacks::PetPackLoader;
    use crate::pet::petpack::{load_petpack_from_dir, resolve_active_assets, MANIFEST_FILE};
    use image::{Rgba, RgbaImage};
    use serde_json::json;
    use std::fs;
    use std::time::Duration;

    let pack = std::env::temp_dir().join(format!("peeko-office-pack-{}.petpack", std::process::id()));
    let keys = pack.join("keys");
    let office = pack.join("office");
    fs::create_dir_all(&keys).unwrap();
    fs::create_dir_all(&office).unwrap();

    let mut seated = RgbaImage::new(FRAME_SIZE as u32, FRAME_SIZE as u32);
    for (origin, size, color) in [(16, 9, [240, 60, 30, 255]), (32, 11, [60, 240, 30, 255])] {
        for y in 7..19 {
            for x in origin..origin + size {
                seated.put_pixel(x, y, Rgba(color));
            }
        }
    }
    for name in ["frontsit", "sleep", "walk", "settle", "stretch", "groom", "crouch", "play", "roll", "eat"] {
        seated.save(keys.join(format!("{name}-00.png"))).unwrap();
    }
    RgbaImage::from_pixel(8, 8, Rgba([255; 4])).save(pack.join("props.png")).unwrap();

    let mut strip = RgbaImage::new((FRAME_SIZE * BOW_STEPS) as u32, FRAME_SIZE as u32);
    let bow_eyes = std::array::from_fn::<_, BOW_STEPS, _>(|index| {
        let offset = FRAME_SIZE * index;
        strip.put_pixel((offset + 120) as u32, 60, Rgba([30 + index as u8, 120, 190, 255]));
        [[100.0, 70.0 + index as f32], [150.0, 75.0 + index as f32]]
    });
    strip.save(office.join("bow.png")).unwrap();

    let manifest_path = pack.join(MANIFEST_FILE);
    let mut manifest = json!({ "id": "office-fixture", "office_file": "office/office.json" });
    fs::write(&manifest_path, manifest.to_string()).unwrap();
    let calibration_path = office.join("office.json");
    let calibration = json!({
        "bow_file": "bow.png",
        "face_anchor_x": 125,
        "neck_cutoff_y": 159,
        "scene_scale": 0.85,
        "upright_eyes": [[100, 66], [150, 71]],
        "frames": bow_eyes.map(|eyes| json!({"eyes": eyes})),
        "paws": [
            { "origin": [16, 7], "size": [9, 12], "edges": [[1, 8], [1, 8], [1, 8], [1, 8], [1, 8], [1, 8]] },
            { "origin": [32, 7], "size": [11, 12], "edges": [[1, 10], [1, 10], [1, 10], [1, 10], [1, 10], [1, 10]] }
        ]
    });
    fs::write(&calibration_path, calibration.to_string()).unwrap();

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let mut loader = PetPackLoader::default();
    let load = |loader: &mut PetPackLoader, dir: String| {
        loader.request(dir, &ctx);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(result) = loader.poll(&ctx) {
                return result.unwrap().atlas;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    let settings = Settings { active_petpack_dir: pack.to_string_lossy().into_owned(), ..Default::default() };
    let startup = resolve_active_assets(&settings.active_petpack_dir).unwrap();
    let startup_atlas = Jb6Atlas::load(&startup).unwrap();
    assert!(startup_atlas.office.is_some());
    assert_eq!(startup_atlas.office_scene_scale(), 0.85);

    let builtin = Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap();
    let behavior = Behavior::new(1, settings.profile.personality);
    let mut stage = StageEvaluator::new(builtin, behavior);
    let mut desk = OfficeDesk::default();
    let builtin_settings = Settings::default();
    desk.prepare_bow(&ctx, &stage, &builtin_settings);
    let builtin_texture = desk.bow.as_ref().unwrap().frame(1.0).unwrap().texture.id();

    stage.reload_atlas(load(&mut loader, settings.active_petpack_dir.clone()));
    desk.invalidate_paw_texture();
    assert!(desk.bow.is_none() && desk.paw_textures.is_none());
    let area = bounds(800.0, 600.0);
    let layout = DeskLayout::fit(area, 400.0, 400.0, stage.atlas.office_scene_scale()).unwrap();
    assert!((layout.cat_scale() - 0.85).abs() < 0.001);
    let mut frame_textures = Vec::new();
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        desk.prepare_bow(ctx, &stage, &settings);
        let upright = desk.head(layout, &stage, &settings);
        assert_eq!(upright.eyes, Some([[100.0, 66.0], [150.0, 71.0]]));
        assert_eq!(upright.texture, None);
        assert!((upright.rect.width() - 320.0 * 0.85).abs() < 0.001);
        assert!((upright.clip().height() / upright.rect.height() - 80.0 / 128.0).abs() < 0.001);
        let expected_x = layout.project(PET_CENTER_X, 0.0).x - upright.rect.width() * 125.0 / FRAME_SIZE as f32;
        assert!((upright.rect.left() - expected_x).abs() < 0.001);
        for (index, eyes) in bow_eyes.into_iter().enumerate() {
            desk.head_dip = bow_progress_for_step(index + 1);
            let head = desk.head(layout, &stage, &settings);
            let texture = head.texture.unwrap();
            assert_ne!(texture, builtin_texture);
            assert_eq!(head.eyes, Some(eyes));
            assert_eq!(head.rect, upright.rect);
            frame_textures.push(texture);
        }
        assert_eq!(frame_textures.iter().collect::<HashSet<_>>().len(), BOW_STEPS);
        let painter = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(area);
        desk.paint(&painter, layout, &stage, &settings, false);
    });
    for (index, texture) in frame_textures.into_iter().enumerate() {
        assert_eq!(
            uploaded_color_image(&output, texture).pixels[60 * FRAME_SIZE + 120],
            rgb(30 + index as u8, 120, 190),
        );
    }
    let paw_ids = desk.paw_textures.as_ref().unwrap().each_ref().map(TextureHandle::id);
    for (index, [r, g, b]) in [[240, 60, 30], [60, 240, 30]].into_iter().enumerate() {
        let paw = uploaded_color_image(&output, paw_ids[index]);
        let width = [9, 11][index];
        assert_eq!(paw.size, [width, 12]);
        assert_eq!(paw.pixels[11 * width], Color32::TRANSPARENT);
        assert_eq!(paw.pixels[11 * width + width / 2], rgb(r, g, b));
    }

    let mut legacy = calibration.clone();
    legacy.as_object_mut().unwrap().remove("scene_scale");
    fs::write(&calibration_path, legacy.to_string()).unwrap();
    let legacy_atlas = load(&mut loader, settings.active_petpack_dir.clone());
    assert!(legacy_atlas.office.is_some());
    assert_eq!(legacy_atlas.office_scene_scale(), 1.0);

    let mut bad = calibration.clone();
    bad["paws"][0]["size"] = json!([9, 0]);
    fs::write(&calibration_path, bad.to_string()).unwrap();
    let malformed = load(&mut loader, settings.active_petpack_dir.clone());
    assert!(malformed.office.is_none());
    assert!(malformed.clips.contains_key("frontsit"));

    let mut bad = calibration.clone();
    bad["bow_file"] = json!("missing.png");
    fs::write(&calibration_path, bad.to_string()).unwrap();
    let (_, assets) = load_petpack_from_dir(&pack).unwrap();
    assert!(Jb6Atlas::load(&assets).unwrap().office.is_none());

    let mut bad = calibration.clone();
    bad["bow_file"] = json!("../office/bow.png");
    fs::write(&calibration_path, bad.to_string()).unwrap();
    assert!(Jb6Atlas::load(&assets).unwrap().office.is_none());

    manifest["office_file"] = json!(calibration_path);
    fs::write(&manifest_path, manifest.to_string()).unwrap();
    assert!(load_petpack_from_dir(&pack).is_err());

    stage.reload_atlas(load(&mut loader, String::new()));
    desk.invalidate_paw_texture();
    desk.prepare_bow(&ctx, &stage, &builtin_settings);
    assert!(desk.paw_textures.is_none());
    let jinbao = desk.bow.as_ref().unwrap();
    assert_eq!(jinbao.last_visible_row, 72);
    assert_eq!(jinbao.upright_eyes[0], [110.03, 100.80]);

    desk.invalidate_paw_texture();
    let tabby = Settings { active_petpack_dir: "orange-tabby-real-walk.petpack".into(), ..builtin_settings };
    desk.prepare_bow(&ctx, &stage, &tabby);
    let tabby = desk.bow.as_ref().unwrap();
    assert_eq!(tabby.last_visible_row, 84);
    assert_eq!(tabby.upright_eyes, [[133.0, 142.0], [151.0, 148.0]]);
    fs::remove_dir_all(&pack).unwrap();
}

#[test]
#[ignore = "set PEEKO_TEST_OFFICE_PACK to the assembled petpack directory"]
fn office_selected_pack_smoke() {
    use crate::pet::behavior::Behavior;
    use crate::pet::jb6_book::Jb6Atlas;
    use crate::pet::office::BOW_STEPS;
    use crate::app::petpacks::PetPackLoader;
    use crate::pet::petpack::resolve_active_assets;

    let active_petpack_dir = std::env::var("PEEKO_TEST_OFFICE_PACK")
        .expect("provide the installed or assembled .petpack path");
    let settings = Settings { active_petpack_dir, ..Default::default() };
    let paths = resolve_active_assets(&settings.active_petpack_dir).unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    assert!(atlas.office.is_some(), "selected pack has no usable authored office art");
    let mut stage = StageEvaluator::new(atlas, Behavior::new(1, settings.profile.personality));
    let office = stage.atlas.office.as_ref().unwrap();
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let mut desk = OfficeDesk::default();
    let area = bounds(800.0, 600.0);
    let layout = DeskLayout::fit(area, 400.0, 400.0, office.scene_scale).unwrap();
    let mut textures = Vec::new();
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        desk.prepare_bow(ctx, &stage, &settings);
        assert_eq!(desk.head(layout, &stage, &settings).eyes, Some(office.upright_eyes));
        for frame in 1..=BOW_STEPS {
            desk.head_dip = bow_progress_for_step(frame);
            let head = desk.head(layout, &stage, &settings);
            assert_eq!(head.eyes, Some(office.bow_eyes[frame - 1]));
            textures.push(head.texture.unwrap());
        }
        let painter = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(area);
        desk.paint(&painter, layout, &stage, &settings, false);
    });
    let mut frame_pixels = HashSet::new();
    let tile = FRAME_SIZE as u32;
    for (index, texture) in textures.iter().enumerate() {
        let rgba = image::imageops::crop_imm(&office.strip, tile * index as u32, 0, tile, tile).to_image();
        let expected = CroppedProp::from_rgba(rgba);
        let expected = ColorImage::from_rgba_premultiplied([FRAME_SIZE, FRAME_SIZE], &expected.rgba_premul);
        let rendered = uploaded_color_image(&output, *texture);
        assert!(rendered == &expected, "uploaded bow texture for frame {} differs from the package", index + 1);
        frame_pixels.insert(rendered.pixels.as_slice());
    }
    assert_eq!(frame_pixels.len(), BOW_STEPS);
    for (paw, sample) in desk.paw_textures.as_ref().unwrap().iter().zip(office.paws) {
        let rendered = uploaded_color_image(&output, paw.id());
        assert_eq!(rendered.size, sample.size);
        assert!(rendered.pixels.iter().any(|pixel| pixel.a() > 180));
    }
    println!(
        "{}: {} distinct bow textures and paw sizes {:?}; neck cutoff row {}.",
        settings.active_petpack_dir,
        textures.len(),
        office.paws.map(|paw| paw.size),
        office.last_visible_row,
    );

    let mut loader = PetPackLoader::default();
    loader.request(String::new(), &ctx);
    let deadline = Instant::now() + std::time::Duration::from_secs(20);
    let builtin = loop {
        if let Some(loaded) = loader.poll(&ctx) {
            break loaded.unwrap().atlas;
        }
        assert!(Instant::now() < deadline, "builtin pack reload timed out");
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    stage.reload_atlas(builtin);
    desk.invalidate_paw_texture();
    assert!(stage.atlas.office.is_none() && desk.bow.is_none() && desk.paw_textures.is_none());
    desk.prepare_bow(&ctx, &stage, &Settings::default());
    let head = desk.bow.as_ref().unwrap();
    assert_eq!(head.last_visible_row, 72);
    assert!(!textures.contains(&head.frame(1.0).unwrap().texture.id()));
    println!("Builtin atlas restored and the previous head and paw caches discarded.");
}

#[test]
fn office_desk_fits_edges_and_projects_every_key() {
    for (width, height) in [(314.0, 300.0), (225.0, 252.0)] {
        for x in [50.0, width - 50.0] {
            let scene = bounds(width, height);
            let layout = DeskLayout::fit(scene, x, height - 6.0, 1.0).unwrap();
            assert!(scene.contains_rect(layout.keyboard));
            assert!(scene.contains_rect(layout.mouse));
            assert!(!layout.keyboard.intersects(layout.mouse.expand(2.0)));
            assert!(!layout.keyboard_contains(layout.keyboard.left_top()));
            let rear_width = layout.project(BOARD_W, 0.0).x - layout.project(0.0, 0.0).x;
            assert!(rear_width < layout.keyboard.width() * 0.90);
            assert!(layout.mouse.right() < layout.keyboard.left());
            assert!(layout.mouse.top() > layout.keyboard.top());
            assert!(layout.mouse.bottom() < layout.keyboard.bottom());
            let mut codes = HashSet::new();
            for key in KEYS {
                assert!(codes.insert(key.code), "duplicate key {}", key.label);
                let center = layout.cap(*key).center();
                assert!(layout.keyboard_contains(layout.project(center.x, center.y)));
                assert!(KEYS.iter().filter(|other| other.code != key.code)
                    .all(|other| !layout.cap(*key).intersects(layout.cap(*other))), "overlap at {}", key.label);
                if key.code != 0 {
                    let input = OfficeFrame {
                        keys: vec![ActiveKey { code: key.code, pressed_at: Instant::now(), held: true }],
                        ..Default::default()
                    };
                    let index = key.typing_paw();
                    let mut desk = OfficeDesk { input, ..Default::default() };
                    for _ in 0..8 {
                        desk.advance(layout, 1.0 / 60.0, false);
                        let pose = desk.paws[index].pose.unwrap();
                        let (wrist, contact) = layout.paw_placement(index, pose, desk.body_x);
                        let toe = contact - Vec2::new(0.0, pose.lift * layout.cat_scale());
                        assert!(wrist.distance(toe) <= MAX_PAW_REACH * layout.cat_scale() + 0.01);
                    }
                    let paw = desk.paws[index];
                    assert!(matches!(paw.strike, Some(Strike::Key(_, code)) if code == key.code));
                    let (_, landing) = layout.paw_placement(index, paw.pose.unwrap(), desk.body_x);
                    let cap_center = layout.project(center.x, center.y) - Vec2::new(0.0, PRESSED_CAP_LIFT * layout.scale);
                    assert!(landing.distance(cap_center) < 0.40, "{}: {landing:?} vs {cap_center:?}", key.label);
                    assert!(scene.contains(landing));
                }
            }
            assert_eq!(codes.len(), 100);
        }
    }
}

#[test]
fn office_private_mode_keeps_keyboard_contacts_quiet() {
    let layout = DeskLayout::fit(bounds(400.0, 360.0), 200.0, 270.0, 1.0).unwrap();
    let mut input = OfficeFrame {
        keys: vec![ActiveKey { code: NUM_ENTER, pressed_at: Instant::now(), held: true }],
        pointer_active: true, ..Default::default()
    };
    assert!(matches!(reach_targets(layout, &input, false)[0].unwrap().strike, Strike::Key(_, NUM_ENTER)));
    input.private_input = true;
    let targets = reach_targets(layout, &input, false);
    assert!(targets[1 - MOUSE_PAW].is_none());
    assert_eq!(targets[MOUSE_PAW].unwrap().strike, Strike::MoveMouse);
    let mut desk = OfficeDesk::default();
    input.pointer_active = false;
    input.private_input = false;
    desk.set_input(input);
    desk.advance(layout, 0.01, false);
    assert!(desk.paws.iter().any(|paw| paw.committed_key.is_some()));
    desk.input.private_input = true;
    desk.advance(layout, 0.01, false);
    assert!(desk.paws.iter().all(|paw| paw.committed_key.is_none()));
    assert_eq!(desk.contacted_keys(layout), [None; 2]);
}

#[test]
fn office_devices_face_the_cat_and_physical_key_sides_follow_the_turn() {
    let layout = DeskLayout::fit(bounds(400.0, 360.0), 250.0, 270.0, 1.0).unwrap();
    let cap = |code| layout.cap(*KEYS.iter().find(|key| key.code == code).unwrap()).center();
    assert!((layout.keyboard.width() - BOARD_W * DESK_SCALE).abs() < 0.01);
    assert!((layout.cat_scale() - 1.0).abs() < 0.01);
    assert!(layout.mouse.right() < layout.keyboard.left());
    assert!(cap(0x20).y < cap(0x1b).y, "spacebar faces the cat");
    assert!(cap(NUM_ENTER).x < cap(b'J').x, "numpad turned along with the letters");
    assert!(cap(0xba).x < PET_CENTER_X && cap(b'J').x > PET_CENTER_X);
    let button = Rect::from_min_size(Pos2::new(1.8, 2.0), Vec2::new(8.8, 12.0));
    let mouse = Vec2::new(22.0, 30.0);
    let turned = turn_device_rect(button, mouse);
    assert!(turned.center().x > mouse.x * 0.5 && turned.center().y > mouse.y * 0.5);
}

#[test]
fn office_left_letter_rows_share_keystrokes_between_both_paws() {
    let now = Instant::now();
    for scene_scale in [1.0, 0.85] {
        for x in [50.0, 157.0, 264.0] {
            let layout = DeskLayout::fit(bounds(314.0, 300.0), x, 260.0, scene_scale).unwrap();
            for [screen_left, screen_right] in [[b'E', b'W'], [b'D', b'S'], [b'C', b'X']] {
                let mut desk = OfficeDesk::default();
                desk.set_input(OfficeFrame {
                    keys: [screen_left, screen_right].map(|code| ActiveKey {
                        code, pressed_at: now, held: true,
                    }).into(),
                    ..Default::default()
                });
                for _ in 0..10 {
                    desk.advance(layout, 1.0 / 60.0, false);
                }

                for (index, code) in [screen_left, screen_right].into_iter().enumerate() {
                    let paw = desk.paws[index];
                    assert_eq!(paw.strike, Some(Strike::Key(now, code)));
                    let (wrist, contact) = layout.paw_placement(index, paw.pose.unwrap(), desk.body_x);
                    let cap = layout.cap(*office_key(code).unwrap()).center();
                    let target = layout.project(cap.x, cap.y) - Vec2::new(0.0, PRESSED_CAP_LIFT * layout.scale);
                    assert!(contact.distance(target) < 0.4, "{code}: {contact:?} vs {target:?}");
                    assert!(wrist.distance(contact) <= MAX_PAW_REACH * layout.cat_scale() + 0.01);
                }
            }
        }
    }
}

#[test]
fn office_paw_taps_again_when_switching_keys_without_releasing() {
    let mut motion = PawMotion::default();
    let layout = DeskLayout::fit(bounds(400.0, 360.0), 250.0, 270.0, 1.0).unwrap();
    let home = DeskLayout::paw_home(0);
    let now = Instant::now();
    let key_contact = |code| {
        let input = OfficeFrame {
            keys: vec![ActiveKey { code, pressed_at: now, held: true }],
            ..Default::default()
        };
        reach_targets(layout, &input, false)[0].unwrap()
    };
    let d = key_contact(b'D');
    let e = key_contact(b'E');
    let initial = motion.step(Some(d), home, 1.0 / 60.0, false).0;
    assert!(initial.lift > 1.0 && initial.point != d.point);
    let settled = motion.step(Some(d), home, 0.12, false);
    assert_eq!(settled.0.point, d.point);
    assert_eq!(settled.0.pressure, 1.0);
    assert!(!settled.1);
    let retap = motion.step(Some(e), home, 1.0 / 60.0, false).0;
    assert!(retap.lift > 1.0 && retap.point != e.point);
    assert!(retap.pressure < settled.0.pressure);
    let reduced_motion = motion.step(Some(e), home, 0.001, true);
    assert_eq!(reduced_motion.0.point, e.point);
    assert_eq!(reduced_motion.0.lift, 0.0);
    let release = motion.step(None, home, 0.15, false);
    assert_eq!(release.0.point, home);
    assert_eq!(release.0.pressure, 0.0);
}

#[test]
fn office_mouse_paw_follows_motion_and_lands_on_each_control() {
    for width in [225.0, 314.0] {
        for x in [50.0, width - 50.0] {
            let layout = DeskLayout::fit(bounds(width, 300.0), x, 260.0, 1.0).unwrap();
            let mut desk = OfficeDesk::default();
            let mut last_point = layout.to_screen(DeskLayout::paw_home(MOUSE_PAW));
            for (motion, buttons, wheel, strike) in [
                ([1.0, -1.0], [false; 3], 0, Strike::MoveMouse),
                ([-1.0, 1.0], [false; 3], 0, Strike::MoveMouse),
                ([0.0; 2], [true, false, false], 0, Strike::ClickMouse(0)),
                ([0.0; 2], [false, true, false], 0, Strike::ClickMouse(1)),
                ([0.0; 2], [false, false, true], 0, Strike::ClickMouse(2)),
                ([0.0; 2], [false; 3], 1, Strike::ScrollMouse(1)),
                ([0.0; 2], [false; 3], -1, Strike::ScrollMouse(-1)),
            ] {
                desk.input = OfficeFrame { pointer_active: true, mouse_motion: motion,
                    mouse_buttons: buttons, wheel, ..Default::default() };
                let mouse = MousePose::new(layout, &desk.input);
                let control = match strike {
                    Strike::ClickMouse(0 | 1) => mouse.button(usize::from(buttons[1]), true),
                    Strike::ClickMouse(2) | Strike::ScrollMouse(_) => mouse.wheel(wheel),
                    _ => mouse.body,
                };
                for _ in 0..14 {
                    desk.advance(layout, 1.0 / 60.0, false);
                    let pose = desk.paws[MOUSE_PAW].pose.unwrap();
                    let (wrist, contact) = layout.paw_placement(MOUSE_PAW, pose, desk.body_x);
                    let toe = contact - Vec2::new(0.0, pose.lift * layout.cat_scale());
                    assert!(wrist.distance(toe) <= MAX_PAW_REACH * layout.cat_scale() + 0.01);
                }
                let paw = desk.paws[MOUSE_PAW];
                assert_eq!(paw.strike, Some(strike));
                let pose = paw.pose.unwrap();
                let (wrist, landing) = layout.paw_placement(MOUSE_PAW, pose, desk.body_x);
                assert!(control.contains(landing), "{strike:?} missed {control:?}: {landing:?}");
                assert!(wrist.distance(landing) < (MOUSE_REACH + 2.0) * layout.cat_scale());
                assert!(landing.distance(last_point) > 0.5);
                last_point = landing;
                assert_eq!(desk.paws[1 - MOUSE_PAW].strike, None);
            }
            desk.input = OfficeFrame::default();
            for _ in 0..14 { desk.advance(layout, 1.0 / 60.0, false); }
            assert_eq!(desk.body_x, 0.0);
            assert_eq!(desk.paws[MOUSE_PAW].pose.unwrap().point, DeskLayout::paw_home(MOUSE_PAW));
        }
    }
}

#[test]
fn office_mouse_paw_waits_for_a_new_mouse_event_after_typing() {
    use std::time::Duration;

    let layout = DeskLayout::fit(bounds(314.0, 300.0), 180.0, 260.0, 1.0).unwrap();
    let mut desk = OfficeDesk::default();
    let first_move = Instant::now();
    let typed_at = first_move + Duration::from_millis(60);
    let next_click = typed_at + Duration::from_millis(30);
    desk.set_input(OfficeFrame {
        mouse_activity_at: Some(first_move), pointer_active: true,
        mouse_motion: [0.7, 0.3], ..Default::default()
    });
    desk.advance(layout, 0.01, true);
    assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::MoveMouse));

    desk.set_input(OfficeFrame { mouse_activity_at: Some(first_move), ..Default::default() });
    for _ in 0..80 {
        assert!(!desk.advance(layout, 0.1, true), "a resting grip must not keep repainting");
        assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::MoveMouse));
    }

    // A key on the other side of the board still frees the mouse paw for typing.
    desk.set_input(OfficeFrame {
        keys: vec![ActiveKey { code: b'Q', pressed_at: typed_at, held: true }],
        mouse_activity_at: Some(first_move), pointer_active: true,
        mouse_buttons: [true, false, false], ..Default::default()
    });
    desk.advance(layout, 0.01, true);
    assert_eq!(desk.paws[1 - MOUSE_PAW].strike, Some(Strike::Key(typed_at, b'Q')));
    assert_eq!(desk.paws[MOUSE_PAW].strike, None);

    // Privacy clears live keys but must not bring back a mouse event already yielded.
    desk.reset_motion();
    desk.set_input(OfficeFrame {
        private_input: true, mouse_activity_at: Some(first_move), pointer_active: true,
        ..Default::default()
    });
    desk.advance(layout, 0.01, true);
    assert_eq!(desk.paws[MOUSE_PAW].strike, None);

    desk.set_input(OfficeFrame {
        keys: vec![ActiveKey { code: 0xa2, pressed_at: typed_at, held: true }],
        mouse_activity_at: Some(next_click), pointer_active: true,
        mouse_buttons: [true, false, false], ..Default::default()
    });
    desk.advance(layout, 0.01, true);
    assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::ClickMouse(0)));
    desk.set_input(OfficeFrame {
        keys: vec![ActiveKey { code: 0xa2, pressed_at: typed_at, held: true }],
        mouse_activity_at: Some(next_click), ..Default::default()
    });
    desk.advance(layout, 0.04, false);
    let grip = desk.paws[MOUSE_PAW].pose.unwrap();
    assert_eq!(grip.lift, 0.0, "the paw slides back to rest on the mouse");
    let (_, contact) = layout.paw_placement(MOUSE_PAW, grip, desk.body_x);
    assert!(MousePose::new(layout, &desk.input).body.contains(contact));
    assert!(!desk.advance(layout, 0.01, true));
    assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::MoveMouse));
}

#[test]
fn office_mouse_and_far_key_do_not_overextend_the_paws() {
    let layout = DeskLayout::fit(bounds(314.0, 300.0), 180.0, 260.0, 1.0).unwrap();
    let now = Instant::now();
    let mut desk = OfficeDesk::default();
    desk.input = OfficeFrame {
        keys: vec![ActiveKey { code: 0x70, pressed_at: now, held: true }], // F1 is at the opposite end.
        mouse_buttons: [true, false, false], pointer_active: true, ..Default::default()
    };
    desk.advance(layout, 0.01, true);
    assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::ClickMouse(0)));
    assert_eq!(desk.paws[1 - MOUSE_PAW].strike, None);
    assert_eq!(desk.contacted_keys(layout), [None; 2], "a key outside both paws' reach only lights");
    assert!(desk.body_x < 0.0);

    desk.input.mouse_buttons = [false; 3];
    desk.input.pointer_active = false;
    desk.advance(layout, 0.01, true);
    assert_eq!(desk.paws[MOUSE_PAW].strike, None);
    assert_eq!(desk.paws[1 - MOUSE_PAW].strike, Some(Strike::Key(now, 0x70)));
    assert!(desk.body_x > 0.0);
    assert_eq!(desk.contacted_keys(layout)[1 - MOUSE_PAW], Some(0x70));
}

#[test]
fn a_short_tap_lights_first_and_lands_once_even_if_already_released() {
    let now = Instant::now();
    for scale in [0.7, 1.0, 1.25] {
        let layout = DeskLayout::fit(bounds(500.0, 400.0), 250.0, 300.0, scale).unwrap();
        let mut desk = OfficeDesk::default();
        let side = office_key(b'J').unwrap().typing_paw();
        desk.input.keys.push(ActiveKey { code: b'J', pressed_at: now, held: false });
        desk.advance(layout, 0.25, false);
        assert_eq!(desk.contacted_keys(layout), [None; 2], "the first repaint can follow a long idle");
        let mut pressures = Vec::new();
        for _ in 0..18 {
            desk.advance(layout, 0.01, false);
            if desk.contacted_keys(layout)[side] == Some(b'J') {
                let pose = desk.paw_pose(side);
                let key = layout.cap(*office_key(b'J').unwrap()).center();
                let (_, toe) = layout.paw_placement(side, pose, desk.body_x);
                assert!(toe.distance(layout.project(key.x, key.y)) < layout.scale * 0.4);
                pressures.push(desk.key_pressure(side, layout));
            }
        }
        assert!(pressures.len() >= 2 && pressures.last().copied().unwrap() > 0.99);
        assert!(pressures.windows(2).all(|pair| pair[0] <= pair[1]));
        assert_eq!(desk.contacted_keys(layout), [None; 2], "old key light cannot start another tap");
        assert_eq!(desk.paws[side].strike, None);
    }
}

#[test]
fn a_busy_paw_finishes_one_stroke_then_uses_only_the_latest_held_key() {
    let now = Instant::now();
    let layout = DeskLayout::fit(bounds(500.0, 400.0), 250.0, 300.0, 1.0).unwrap();
    let mut desk = OfficeDesk::default();
    let side = office_key(b'J').unwrap().typing_paw();
    for (offset, code) in [b'J', b'I', b'K'].into_iter().enumerate() {
        desk.input.keys.push(ActiveKey {
            code, pressed_at: now + std::time::Duration::from_millis(10 * offset as u64), held: true,
        });
        desk.advance(layout, 0.01, false);
        assert_eq!(desk.paws[side].strike, Some(Strike::Key(now, b'J')));
        assert_eq!(desk.contacted_keys(layout)[side], None);
    }
    let mut landings = Vec::new();
    for _ in 0..30 {
        desk.advance(layout, 0.01, false);
        if let Some(code) = desk.contacted_keys(layout)[side] {
            if landings.last() != Some(&code) { landings.push(code); }
        }
    }
    assert_eq!(landings, [b'J', b'K']);
    for key in &mut desk.input.keys { key.held = false; }
    desk.input.keys.pop();
    for _ in 0..18 {
        desk.advance(layout, 0.01, false);
        assert_eq!(desk.contacted_keys(layout)[side], None, "superseded keys must not replay");
    }
}

#[test]
fn office_jinbao_short_first_key_finishes_the_reach_from_the_mouse() {
    let layout = DeskLayout::fit(bounds(470.0, 340.0), 220.0, 290.0, 1.0).unwrap();
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let mut desk = OfficeDesk {
        bow: OfficeBow::load(&ctx, None, &Settings::default()), ..Default::default()
    };
    assert!(desk.jinbao_art());
    let dt = 1.0 / 120.0;
    for code in [b'D', b'A', 0x70] {
        desk.reset_motion();
        desk.set_input(OfficeFrame::default());
        for _ in 0..75 { desk.advance(layout, dt, false); }
        assert!(desk.paw_pose(MOUSE_PAW).point.x < 0.0);
        let side = office_key(code).unwrap().typing_paw();
        desk.input.keys.push(ActiveKey { code, pressed_at: Instant::now(), held: true });
        let mut landed = false;
        for frame in 0..60 {
            if frame == 4 { desk.input.keys[0].held = false; }
            if frame == 18 { desk.input.keys.clear(); }
            desk.advance(layout, dt, false);
            landed |= desk.contacted_keys(layout)[side] == Some(code) && desk.key_pressure(side, layout) > 0.99;
        }
        assert!(landed, "a released first key must finish its one long reach: {code}");
        assert!(desk.paws[side].committed_key.is_none());
    }
}

#[test]
fn nearby_keys_keep_the_chest_planted_and_only_the_reaching_shoulder_advances() {
    let now = Instant::now();
    let layout = DeskLayout::fit(bounds(500.0, 400.0), 250.0, 300.0, 1.0).unwrap();
    let mut desk = OfficeDesk::default();
    desk.input.keys.push(ActiveKey { code: b'D', pressed_at: now, held: true });
    for _ in 0..18 { desk.advance(layout, 0.01, false); }
    let planted = desk.body_x;
    let old_contact = desk.paw_pose(office_key(b'D').unwrap().typing_paw()).point;
    desk.input.keys[0] = ActiveKey {
        code: b'F', pressed_at: now + std::time::Duration::from_millis(180), held: true,
    };
    for _ in 0..18 {
        desk.advance(layout, 0.01, false);
        assert!((desk.body_x - planted).abs() < 0.1);
    }
    let side = office_key(b'F').unwrap().typing_paw();
    assert_ne!(desk.paw_pose(side).point, old_contact);
    let root = DeskLayout::paw_wrist(side);
    let foreleg = |distance: f32| PawPose {
        point: root + Vec2::new(distance, 12.0), extension: 1.0, pressure: 0.0, lift: 0.0,
    };
    let (near, _) = layout.paw_placement(side, foreleg(18.0), 0.0);
    let (far, _) = layout.paw_placement(side, foreleg(85.0), 0.0);
    assert_eq!(near, layout.to_screen(root));
    assert!((far.y - near.y - SHOULDER_FORWARD * layout.cat_scale()).abs() < 0.01);
    let other = 1 - side;
    let (resting, _) = layout.paw_placement(other, PawPose::rest(DeskLayout::paw_home(other)), 0.0);
    assert_eq!(resting, layout.to_screen(DeskLayout::paw_wrist(other)));
}

#[test]
fn office_native_bounds_cover_the_mouse_and_keyboard() {
    let x = 600.0;
    for scene_scale in [1.0, 0.85] {
        let props = world_bounds(x, scene_scale);
        let padded = Rect::from_min_max(
            props.min - Vec2::new(4.0, HEAD_CLEARANCE * scene_scale + 4.0),
            props.max + Vec2::splat(4.0),
        );
        let layout = DeskLayout::fit(padded, x, WORLD_GROUND_Y, scene_scale).unwrap();
        assert!((layout.cat_scale() - scene_scale).abs() < 0.01);
        assert!((props.left() - layout.mouse.left()).abs() < 0.01);
        assert!((props.right() - layout.keyboard.right()).abs() < 0.01);
        assert!((props.bottom() - layout.keyboard.bottom()).abs() < 0.01);
        assert!(layout.keyboard_contains(layout.keyboard.center()));
        assert!(layout.mouse_contains(layout.mouse.center()));
        assert!(!layout.keyboard_contains(layout.keyboard.left_top()));
        assert!(!layout.contains(layout.keyboard.left_center().lerp(layout.mouse.right_center(), 0.5)));
    }
}

#[test]
fn office_typing_head_eases_in_and_bridges_short_pauses() {
    let layout = DeskLayout::fit(bounds(314.0, 300.0), 180.0, 260.0, 1.0).unwrap();
    let mut desk = OfficeDesk::default();
    let now = Instant::now();
    let dt = 1.0 / 60.0;
    desk.input.keys.push(ActiveKey { code: b'D', pressed_at: now, held: true });
    assert!(desk.advance(layout, 0.1, false));
    assert!(desk.head_dip > 0.0 && desk.head_dip <= dt / HEAD_LOWER_SECS,
        "the head must ease in even after a long idle frame");
    for _ in 0..14 { desk.advance(layout, dt, false); }
    assert_eq!(desk.head_dip, 1.0);
    assert!(!desk.advance(layout, dt, false), "a settled held key needs no continuous repaint");

    for (i, code) in [b'J', b'R', b'K'].into_iter().enumerate() {
        desk.input.keys.clear();
        for _ in 0..10 { assert!(desk.advance(layout, dt, false)); }
        assert_eq!(desk.head_dip, 1.0, "brief gaps must not raise the head");
        let pressed_at = now + std::time::Duration::from_millis(180 * (i as u64 + 1));
        desk.input.keys.push(ActiveKey { code, pressed_at, held: false });
        desk.advance(layout, dt, false);
        assert_eq!(desk.head_dip, 1.0);
    }

    // The input monitor still paints this released key for a few frames.
    for _ in 0..8 { desk.advance(layout, dt, false); }
    desk.input.keys.clear();
    for _ in 0..14 { desk.advance(layout, dt, false); }
    assert_eq!(desk.head_dip, 1.0, "at 367 ms the forepaws can settle before the eyes lift");
    for _ in 0..4 { desk.advance(layout, dt, false); }
    assert!(desk.head_dip > 0.0 && desk.head_dip < 1.0, "release eases upward");
    for _ in 0..32 { desk.advance(layout, dt, false); }
    assert_eq!(desk.head_dip, 0.0);
    assert!(!desk.advance(layout, dt, false));
}

#[test]
fn office_pressed_toes_spread_at_the_pad_without_sliding_the_contact() {
    let wrist = Pos2::new(78.0, 65.0);
    let contact = Pos2::new(94.0, 106.0);
    let resting = jinbao_paw_bands(1, wrist, contact, 1.0, PawPose::rest(contact));
    let mut pressed = resting;
    compress_toes(&mut pressed, 0.0);
    assert_eq!(pressed, resting);
    compress_toes(&mut pressed, 1.0);
    assert_eq!(pressed[..3], resting[..3]);
    assert_eq!(pressed[5].0, resting[5].0);
    assert!(pressed[3].0.distance(contact) < resting[3].0.distance(contact));
    assert!(pressed[4].2 > resting[4].2 * 1.05);
}

#[test]
fn office_typing_head_respects_private_input_and_reduced_motion() {
    let layout = DeskLayout::fit(bounds(314.0, 300.0), 180.0, 260.0, 1.0).unwrap();
    let mut desk = OfficeDesk::default();
    desk.input.pointer_active = true;
    desk.input.mouse_buttons[0] = true;
    desk.advance(layout, 0.1, false);
    assert_eq!(desk.head_dip, 0.0);

    desk.input.keys.push(ActiveKey { code: b'D', pressed_at: Instant::now(), held: true });
    desk.input.private_input = true;
    desk.advance(layout, 0.1, false);
    assert_eq!(desk.head_dip, 0.0);
    desk.input.private_input = false;
    desk.advance(layout, 0.1, false);
    let dipped = desk.head_dip;
    assert!(dipped > 0.0, "keyboard feedback still dips while clicking the mouse");
    desk.input.private_input = true;
    desk.advance(layout, 0.02, false);
    assert!(desk.head_dip < dipped);
    assert_eq!(desk.typing_grace_secs, 0.0);

    desk.input.private_input = false;
    desk.advance(layout, 0.1, true);
    assert_eq!(desk.head_dip, 0.0);
    desk.advance(layout, 0.1, false);
    assert!(desk.head_dip > 0.0);
    desk.reset_motion();
    assert_eq!(desk.head_dip, 0.0);
    assert_eq!(desk.typing_grace_secs, 0.0);
}

#[test]
fn office_nap_uses_each_characters_sleep_pose_and_wakes_on_input() {
    use crate::config::AssetPaths;
    use crate::pet::behavior::Behavior;
    use crate::pet::petpack::load_petpack_from_dir;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root");
    let local_packs = [
        "resources/petpacks/橘虎斑角色包/orange-tabby-real-walk.petpack",
        "resources/petpacks/暹罗猫角色包/siamese-seal-point.petpack",
        "resources/petpacks/柴犬角色包/shiba-light-tan.petpack",
    ];
    let roles = std::iter::once(String::new()).chain(local_packs.iter().map(|path| {
        let dir = root.join(path);
        assert!(dir.is_dir(), "测试角色包不存在：{}", dir.display());
        dir.to_string_lossy().into_owned()
    }));
    for active_petpack_dir in roles {
        let paths = if active_petpack_dir.is_empty() {
            AssetPaths::discover().unwrap()
        } else {
            load_petpack_from_dir(Path::new(&active_petpack_dir)).unwrap().1
        };
        let settings = Settings { active_petpack_dir, ..Default::default() };
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let stage = StageEvaluator::new(atlas, Behavior::new(1, settings.profile.personality));
        let scene = bounds(314.0, 300.0);
        let layout = DeskLayout::fit(scene, 180.0, 260.0, stage.atlas.office_scene_scale()).unwrap();
        let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
        let mouse = Instant::now();
        let dt = 1.0 / 60.0;
        let mut desk = OfficeDesk::default();
        let mut closed_texture = None;
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            desk.set_input(OfficeFrame { mouse_activity_at: Some(mouse), ..Default::default() });
            desk.prepare_bow(ctx, &stage, &settings);
            let upright = desk.head(layout, &stage, &settings);
            assert!(!upright.over_desk);
            for _ in 0..20 { desk.advance(layout, dt, false); }
            assert!(desk.paws[MOUSE_PAW].pose.unwrap().point.x < 0.0);

            desk.set_input(OfficeFrame {
                mouse_activity_at: Some(mouse),
                idle_long_enough_to_nap: true,
                ..Default::default()
            });
            desk.prepare_bow(ctx, &stage, &settings);
            assert!(desk.advance(layout, dt, false));
            assert!((0.0..1.0).contains(&desk.nap_progress));
            for _ in 0..45 { desk.advance(layout, dt, false); }
            assert_eq!(desk.nap_progress, 1.0);
            assert!(!desk.advance(layout, dt, false));
            let sleeping = desk.head(layout, &stage, &settings);
            assert!(sleeping.over_desk && sleeping.eyes.is_none());
            assert!(layout.keyboard.top() + 7.0 * layout.scale < sleeping.bottom);
            assert!(sleeping.bottom < layout.keyboard.bottom());
            assert!(sleeping.mask.opaque_bounds_uv().is_some());
            for (index, paw) in desk.paws.iter().enumerate() {
                assert!(paw.pose.unwrap().point.distance(DeskLayout::paw_nap(index)) < 0.001);
            }
            closed_texture = sleeping.texture;

            desk.set_input(OfficeFrame {
                mouse_activity_at: Some(mouse),
                keys: vec![ActiveKey { code: b'A', pressed_at: mouse, held: true }],
                ..Default::default()
            });
            assert!(desk.advance(layout, dt, false));
            assert!(desk.nap_progress < 1.0);
            for _ in 0..30 { desk.advance(layout, dt, false); }
            assert_eq!(desk.nap_progress, 0.0);
            assert!(!desk.head(layout, &stage, &settings).over_desk);

            desk.set_input(OfficeFrame { idle_long_enough_to_nap: true, ..Default::default() });
            desk.advance(layout, dt, true);
            assert_eq!(desk.nap_progress, 1.0);
            let moved = mouse + std::time::Duration::from_secs(61);
            desk.set_input(OfficeFrame {
                mouse_activity_at: Some(moved),
                pointer_active: true,
                ..Default::default()
            });
            desk.advance(layout, dt, true);
            assert_eq!(desk.nap_progress, 0.0);
            assert!(desk.paws[MOUSE_PAW].pose.unwrap().point.x < 0.0);
            desk.invalidate_paw_texture();
            assert!(desk.nap_portraits.is_none());
        });
        let uploaded = uploaded_color_image(&output, closed_texture.unwrap());
        if settings.active_petpack_dir.is_empty() {
            let strip = image::load_from_memory(include_bytes!("../../../../../../resources/office-poses/jinbao-office-nap-strip.png")).unwrap().into_rgba8();
            let tile = FRAME_SIZE as u32;
            let pose = CroppedProp::from_rgba(image::imageops::crop_imm(&strip, 11 * tile, 0, tile, tile).to_image());
            assert_eq!(uploaded, &ColorImage::from_rgba_premultiplied([FRAME_SIZE; 2], &pose.rgba_premul));
            continue;
        }
        let actual = stage.atlas.key_frame("blink", 2, false);
        let expected = ColorImage::from_rgba_premultiplied(
            [FRAME_SIZE, FRAME_SIZE],
            actual.pixels.as_slice(),
        );
        assert_eq!(uploaded, &expected, "nap must use the selected character's closed-eye art");
    }
}

#[test]
fn office_head_slice_removes_the_hidden_rows() {
    let source = AlphaMask128 { bits: [u64::MAX; 256] };
    let clipped = clipped_head_mask(&source, 66);
    assert!(clipped.hit(0.5, 0.35, 0));
    assert!(!clipped.hit(0.5, 0.65, 1));
}

#[test]
fn office_jinbao_paws_blend_at_the_keyboard_rim_and_land_on_target() {
    let layout = DeskLayout::fit(bounds(400.0, 360.0), 200.0, 270.0, 1.0).unwrap();
    let scale = layout.cat_scale();
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let fur = ctx.load_texture("test-fur", ColorImage::new([1, 1], Color32::WHITE), TextureOptions::LINEAR);
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        let painter = ctx.layer_painter(egui::LayerId::background());
        for index in 0..2 {
            for lift in [0.0, 5.8] {
                let pose = PawPose { lift, ..PawPose::rest(DeskLayout::paw_home(index)) };
                let (wrist, contact) = layout.paw_placement(index, pose, 0.0);
                let bands = jinbao_paw_bands(index, wrist, contact, scale, pose);
                let root = bands[0].0;
                let toe = bands.last().unwrap().0;
                assert!((0.0..=12.0 * scale).contains(&(layout.keyboard.top() - root.y)));
                let inward = if index == MOUSE_PAW { 1.0 } else { -1.0 };
                assert!((toe.x - root.x) * inward > 3.0 * scale);
                assert!(bands.windows(2).all(|pair| pair[0].0.y < pair[1].0.y));
                assert_eq!(toe, contact + Vec2::new(0.0, (3.6 - lift) * scale));
                let paw = Forepaw { bands, pose, contact, pressure: 0.0 };
                paint_front_paw(&painter, &fur, &paw, true, scale);
            }
        }
    });
    let paws: Vec<_> = output.shapes.iter().filter_map(|shape| match &shape.shape {
        Shape::Mesh(mesh) if mesh.texture_id == fur.id() => Some(mesh),
        _ => None,
    }).collect();
    assert_eq!(paws.len(), 4);
    for mesh in paws {
        assert_eq!(mesh.vertices.first().unwrap().color, Color32::TRANSPARENT);
        assert_eq!(mesh.vertices.last().unwrap().color, Color32::WHITE);
        // A partially transparent join must not brighten the underlying fur.
        assert!(mesh.vertices.iter().all(|v| v.color.to_array() == [v.color.a(); 4]));
    }
}

#[test]
fn office_foreleg_seam_and_napping_head_are_always_selectable() {
    use crate::config::AssetPaths;
    use crate::pet::behavior::Behavior;

    let settings = Settings::default();
    let atlas = Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap();
    let stage = StageEvaluator::new(atlas, Behavior::new(1, settings.profile.personality));
    let layout = DeskLayout::fit(bounds(400.0, 360.0), 200.0, 270.0, 1.0).unwrap();
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let mut desk = OfficeDesk::default();
    let mouse_at = Instant::now();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        desk.prepare_bow(ctx, &stage, &settings);

        // 1. Neck seam right above keyboard.top() must never be dead.
        let head = desk.head(layout, &stage, &settings);
        let face_x = layout.project(PET_CENTER_X, 0.0).x;
        let seam = Pos2::new(face_x, layout.keyboard.top() - 0.5);
        assert!(!layout.contains(seam));
        assert!(head.stage_point(&stage, seam).is_some(), "neck seam must stay hit-testable");
        assert!(desk.hit_cat_stage_point(layout, &head, &stage, seam).is_some());

        // 2. Foreleg reaching across MOUSE_GAP onto the mouse must be hit-testable and in cat_mask.
        desk.set_input(OfficeFrame {
            mouse_activity_at: Some(mouse_at),
            pointer_active: true,
            ..Default::default()
        });
        desk.advance(layout, 0.01, true);
        let head_mouse = desk.head(layout, &stage, &settings);
        let bands = desk.forepaws(layout)[MOUSE_PAW].bands;
        let arm_mid = bands[1].0;
        assert!(desk.paw_contains(layout, arm_mid), "foreleg midpoint must hit paw capsule");
        let mut stamped = head_mouse.mask.clone();
        desk.stamp_paws_into_mask(layout, head_mouse.rect, &mut stamped);
        let uv = (arm_mid - head_mouse.rect.min) / head_mouse.rect.size();
        assert!(stamped.hit(uv.x, uv.y, 1), "foreleg must be stamped into HitSnapshot cat_mask");
        if !layout.contains(arm_mid) {
            assert!(
                desk.hit_cat_stage_point(layout, &head_mouse, &stage, arm_mid).is_some(),
                "foreleg outside keyboard/mouse must select the cat",
            );
        }

        // 3. When napping on the keyboard, the sleeping head takes priority over the desk beneath it.
        desk.set_input(OfficeFrame { idle_long_enough_to_nap: true, ..Default::default() });
        desk.prepare_bow(ctx, &stage, &settings);
        desk.advance(layout, 0.01, true);
        let nap_head = desk.head(layout, &stage, &settings);
        assert!(nap_head.over_desk());
        let nap_muzzle = Pos2::new(face_x, layout.keyboard.top() + 5.0 * layout.scale);
        assert!(layout.keyboard_contains(nap_muzzle));
        assert!(nap_head.stage_point(&stage, nap_muzzle).is_some());
        assert!(
            desk.hit_cat_stage_point(layout, &nap_head, &stage, nap_muzzle).is_some(),
            "napping head over keyboard must hit the cat",
        );
        assert!(
            !desk.desk_blocks_point(layout, &nap_head, &stage, nap_muzzle),
            "keyboard beneath napping head must not steal pointer events",
        );

        // 4. Full painted foreleg edge width (up to ~95% half_width) must be hit-testable
        // and stamped into cat_mask so outstretched arms have no dead click-through margin.
        let mut reach_desk = OfficeDesk::default();
        reach_desk.set_input(OfficeFrame {
            keys: vec![ActiveKey { code: b'Q', pressed_at: mouse_at, held: true }],
            ..Default::default()
        });
        reach_desk.advance(layout, 0.01, true);
        let reach_head = reach_desk.head(layout, &stage, &settings);
        let right_paw = &reach_desk.forepaws(layout)[1];
        let (a, _, wa) = right_paw.bands[1];
        let (b, _, wb) = right_paw.bands[2];
        let tangent = (b - a).normalized();
        let normal = Vec2::new(-tangent.y, tangent.x);
        let mid = a.lerp(b, 0.5);
        let edge_offset = (wa + wb) * 0.5 * 0.92 * layout.cat_scale();
        for sign in [-1.0_f32, 1.0_f32] {
            let edge_pt = mid + normal * (sign * edge_offset);
            assert!(
                reach_desk.paw_contains(layout, edge_pt),
                "outstretched foreleg outer edge {edge_pt:?} must not be click-through",
            );
            assert!(reach_desk.contains_pet_or_desk(layout, &reach_head, &stage, edge_pt));
        }
        assert!(reach_desk.contains_pet_or_desk(layout, &reach_head, &stage, layout.keyboard.center()));
        assert!(reach_desk.contains_pet_or_desk(layout, &reach_head, &stage, layout.mouse.center()));
        let empty_sky = Pos2::new(face_x, 8.0);
        assert!(!reach_desk.contains_pet_or_desk(layout, &reach_head, &stage, empty_sky));
    });
}

#[test]
fn jinbao_sleep_strip_has_one_solid_outline_and_lands_on_the_keys() {
    let strip = image::load_from_memory(include_bytes!("../../../../../../resources/office-poses/jinbao-office-nap-strip.png"))
        .unwrap().into_rgba8();
    let tile = FRAME_SIZE as u32;
    assert_eq!(strip.dimensions(), (tile * 12, tile));
    let mut previous_bottom = 144_i32;
    for index in 0..12 {
        let frame = image::imageops::crop_imm(&strip, index * tile, 0, tile, tile);
        let mut translucent = 0;
        let mut bottom = 0;
        for (x, y, pixel) in image::GenericImageView::pixels(&*frame) {
            translucent += usize::from((1..92).contains(&pixel[3]));
            if (75..166).contains(&x) && pixel[3] >= 160 { bottom = bottom.max(y as i32); }
        }
        assert!(translucent < 260, "sleep frame {index} has a second translucent silhouette");
        assert!((bottom - previous_bottom).abs() <= 4, "sleep frame {index} jumps at the desk");
        previous_bottom = bottom;
    }
    assert!(previous_bottom > 150);
}

#[test]
fn office_bow_anchor_matches_upright_without_jump() {
    use crate::config::AssetPaths;
    use crate::pet::behavior::Behavior;

    let settings = Settings::default();
    let atlas = Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap();
    let stage = StageEvaluator::new(atlas, Behavior::new(1, settings.profile.personality));
    let layout = DeskLayout::fit(bounds(400.0, 360.0), 200.0, 270.0, 1.0).unwrap();
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let mut desk = OfficeDesk::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        desk.prepare_bow(ctx, &stage, &settings);
        let upright = desk.head(layout, &stage, &settings);
        for step in 1..=crate::pet::office::BOW_STEPS {
            desk.head_dip = bow_progress_for_step(step);
            let bowed = desk.head(layout, &stage, &settings);
            assert_eq!(bowed.rect, upright.rect, "step {step} jumped anchor rect");
            assert_eq!(bowed.bottom, upright.bottom, "step {step} jumped bottom clip");
        }
    });
}

#[test]
fn office_bow_strips_have_no_stray_dust_or_ghost_halos() {
    use crate::pet::office::BOW_STEPS;

    let strips: [(&str, &[u8], u32); 2] = [
        ("jinbao", include_bytes!("../../../../../../resources/office-poses/jinbao-office-bow-strip.png"), 68),
        ("tabby", include_bytes!("../../../../../../resources/office-poses/tabby-office-bow-strip.png"), 105),
    ];
    for (name, bytes, dust_y) in strips {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .unwrap()
            .into_rgba8();
        assert_eq!(img.dimensions(), ((FRAME_SIZE * BOW_STEPS) as u32, FRAME_SIZE as u32));
        for step in 0..BOW_STEPS {
            let x0 = (step * FRAME_SIZE) as u32;
            let mut dust = 0usize;
            let mut faint = 0usize;
            let mut solid = 0usize;
            for y in 0..FRAME_SIZE as u32 {
                for x in 0..FRAME_SIZE as u32 {
                    let a = img.get_pixel(x0 + x, y).0[3];
                    if y < dust_y && a > 0 {
                        dust += 1;
                    }
                    if (1..92).contains(&a) {
                        faint += 1;
                    }
                    if a >= 240 {
                        solid += 1;
                    }
                }
            }
            assert_eq!(dust, 0, "{name} frame {} has {dust} stray dust pixels above y={dust_y}", step + 1);
            assert!(faint < 250, "{name} frame {} has {faint} faint ghost pixels", step + 1);
            assert!(solid > 1200, "{name} frame {} lost solid opacity ({solid}px)", step + 1);
        }
    }
}
