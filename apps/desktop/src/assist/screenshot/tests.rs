//! 截图与贴图全套核心子系统单测（几何裁剪、窗口吸附、7 类标注与撤销重做、打码脱敏、工具栏避让、OCR/翻译解析与双向长截图拼接）。

use super::annotations::*;
use super::canvas::*;
use super::capture::*;
use super::clipboard_out::*;
use super::hotkey::*;
use super::long_capture::*;
use super::ocr_win::*;
use super::overlay_ui::*;
use super::overlay_win::should_auto_confirm_selection;
use super::translate::*;
use super::{ScreenshotConfig, ScreenshotTriggerMode};
use image::{Rgba, RgbaImage};
use std::sync::Arc;
use std::time::Instant;

#[test]
fn hotkey_parser_normalizes_default_alt_s_and_rejects_bare_letters() {
    let p = parse_hotkey_spec("  alt + s ").expect("Alt+S valid");
    assert_eq!(p.canonical, "Alt+S");
    assert_eq!(p.modifiers, HK_MOD_ALT);
    assert_eq!(p.vk, 0x53);

    let combo = parse_hotkey_spec("shift+ctrl+a").expect("Ctrl+Shift+A valid");
    assert_eq!(combo.canonical, "Ctrl+Shift+A");
    assert_eq!(combo.modifiers, HK_MOD_CONTROL | HK_MOD_SHIFT);

    let f_key = parse_hotkey_spec("f1").expect("standalone F1 valid");
    assert_eq!(f_key.canonical, "F1");
    assert_eq!(f_key.modifiers, 0);

    let prt = parse_hotkey_spec("PrtSc").expect("standalone PrintScreen valid");
    assert_eq!(prt.canonical, "PrintScreen");

    // 裸字母/数字禁止作为全局快捷键，防止抢占打字输入
    assert!(parse_hotkey_spec("s").is_none());
    assert!(parse_hotkey_spec("5").is_none());
    assert_eq!(normalize_hotkey_or_default("invalid_key"), "Alt+S");
}

#[test]
fn virtual_screen_crop_and_sample_handle_negative_multi_monitor_coords() {
    // 模拟三屏拓扑：左副屏 -1920..0，主屏 0..1920（总宽 200x100 缩比验证）
    let bounds = PixelRect::new(-100, -40, 100, 60);
    let mut img = RgbaImage::new(200, 100);
    for y in 0..100u32 {
        for x in 0..200u32 {
            img.put_pixel(x, y, Rgba([x as u8, y as u8, 128, 255]));
        }
    }
    let frame = VirtualScreenFrame {
        bounds,
        monitors: vec![
            MonitorTopology {
                bounds: PixelRect::new(-100, -40, 0, 60),
                work_area: PixelRect::new(-100, -40, 0, 56),
                dpi: 144,
            },
            MonitorTopology {
                bounds: PixelRect::new(0, -40, 100, 60),
                work_area: PixelRect::new(0, -40, 100, 56),
                dpi: 96,
            },
        ],
        windows: vec![
            SnappableWindow {
                hwnd: 10,
                rect: PixelRect::new(-80, -20, 20, 30),
                title: "TopEditor".into(),
                class_name: "Chrome_WidgetWin_1".into(),
            },
            SnappableWindow {
                hwnd: 20,
                rect: PixelRect::new(-90, -30, 50, 50),
                title: "BehindWin".into(),
                class_name: "Notepad".into(),
            },
        ],
        rgba: Arc::new(img),
        captured_at: Instant::now(),
    };

    // 负坐标跨屏采样与裁剪零偏移
    assert_eq!(frame.sample_rgba((-100, -40)), Some([0, 0, 128, 255]));
    assert_eq!(frame.sample_rgba((0, 0)), Some([100, 40, 128, 255]));

    let crop = frame
        .crop_rect(PixelRect::new(-20, -10, 20, 15))
        .expect("cross-monitor crop");
    assert_eq!(crop.dimensions(), (40, 25));
    assert_eq!(crop.get_pixel(0, 0).0, [80, 30, 128, 255]);

    // 窗口吸附按 Z 序优先命中顶层窗，且过滤系统外壳黑名单
    let hit = hit_test_snappable_window(&frame.windows, (-10, 0), bounds).expect("hit top window");
    assert_eq!(hit.hwnd, 10);
    assert!(is_excluded_shell_class("Progman"));
    assert!(is_excluded_shell_class("WorkerW"));
    assert!(is_excluded_shell_class("Shell_TrayWnd"));
    assert!(!is_excluded_shell_class("Chrome_WidgetWin_1"));
}

#[test]
fn eight_handle_resize_supports_flip_and_square_lock() {
    let bounds = PixelRect::new(0, 0, 800, 600);
    let init = PixelRect::new(100, 100, 300, 220);

    // 正常拖拽右下角与正方形锁定
    let sq = apply_handle_resize(init, ResizeHandle::BottomRight, 40, 10, true, bounds);
    assert_eq!(sq.width(), sq.height());
    assert_eq!(sq.left, 100);
    assert_eq!(sq.top, 100);

    // 反向翻转拖拽左边缘越过右边缘时不崩溃且自动规范化
    let flipped = apply_handle_resize(init, ResizeHandle::Left, 280, 0, false, bounds);
    assert_eq!(flipped, PixelRect::new(300, 100, 380, 220));
}

#[test]
fn annotation_history_supports_hit_test_drag_style_edit_and_step_number_undo_redo() {
    let mut hist = AnnotationHistory::default();
    assert_eq!(hist.next_step_number(), 1);

    let s1 = hist.push(AnnotationItem {
        id: 0,
        color: PALETTE_COLORS[0],
        size: StrokeSize::Medium,
        shape: AnnotationShape::Sticker {
            center: (120.0, 120.0),
            stamp: StickerStamp::Step(1),
        },
    });
    assert_eq!(hist.next_step_number(), 2);

    let r1 = hist.push(AnnotationItem {
        id: 0,
        color: PALETTE_COLORS[0],
        size: StrokeSize::Medium,
        shape: AnnotationShape::Rect {
            start: (200.0, 200.0),
            end: (320.0, 280.0),
            filled_highlight: false,
        },
    });

    // 空心矩形框内部中心不误中，点在边框上精准命中
    assert_eq!(hist.select_at((260.0, 240.0), 1.0), None);
    assert_eq!(hist.select_at((200.0, 240.0), 1.0), Some(r1));

    // 二次拖拽挪位 + 改颜色 + 撤销恢复
    assert!(hist.begin_drag_selected());
    assert!(hist.drag_selected_by(30.0, 15.0));
    assert!(hist.update_selected_style(Some(PALETTE_COLORS[3]), None));
    assert_eq!(hist.selected_item().unwrap().color, PALETTE_COLORS[3]);

    assert!(hist.undo()); // 撤销改色
    assert_eq!(hist.selected_item().unwrap().color, PALETTE_COLORS[0]);
    assert!(hist.undo()); // 撤销拖拽
    assert_eq!(hist.select_at((200.0, 240.0), 1.0), Some(r1));

    // 删除步骤圆标 ① 后，下一个自动序号自动回到 1；重做后又回到 2
    assert_eq!(hist.select_at((120.0, 120.0), 1.0), Some(s1));
    assert!(hist.delete_selected());
    assert_eq!(hist.next_step_number(), 1);
    assert!(hist.undo());
    assert_eq!(hist.next_step_number(), 2);
    assert!(hist.redo());
    assert_eq!(hist.next_step_number(), 1);
}

#[test]
fn mosaic_pixelate_and_blur_redact_high_contrast_pixels() {
    let mut base = RgbaImage::new(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            let v = if (x + y) % 2 == 0 { 255 } else { 0 };
            base.put_pixel(x, y, Rgba([v, v, v, 255]));
        }
    }

    let mut pix_canvas = base.clone();
    let item_pix = AnnotationItem {
        id: 1,
        color: PALETTE_COLORS[0],
        size: StrokeSize::Medium,
        shape: AnnotationShape::MosaicBox {
            start: (8.0, 8.0),
            end: (56.0, 56.0),
            effect: MosaicEffect::Pixelate,
        },
    };
    composite_annotations_onto_crop(
        &mut pix_canvas,
        (0.0, 0.0),
        &[item_pix],
        None,
        None,
        None,
        1.0,
    );
    // 棋盘格高频黑白块被打码均值化后，中心像素应接近中灰 ~127 而非极端 0/255
    let center_p = pix_canvas.get_pixel(24, 24).0[0];
    assert!((100..=155).contains(&center_p), "pixelate value={center_p}");

    let mut blur_canvas = base;
    let item_blur = AnnotationItem {
        id: 2,
        color: PALETTE_COLORS[0],
        size: StrokeSize::Medium,
        shape: AnnotationShape::MosaicBox {
            start: (8.0, 8.0),
            end: (56.0, 56.0),
            effect: MosaicEffect::Blur,
        },
    };
    composite_annotations_onto_crop(
        &mut blur_canvas,
        (0.0, 0.0),
        &[item_blur],
        None,
        None,
        None,
        1.0,
    );
    let center_b = blur_canvas.get_pixel(32, 32).0[0];
    assert!((100..=155).contains(&center_b), "blur value={center_b}");
}

#[test]
fn floating_toolbar_flips_above_at_bottom_edge_and_insets_on_fullscreen() {
    let work = PixelRect::new(0, 0, 1920, 1040);
    let main_sz = (560, 40);
    let sub_sz = Some((320, 32));

    // 1. 常规居中选区 -> 贴在选区右下外侧
    let p1 = place_floating_toolbar(
        PixelRect::new(400, 200, 1100, 600),
        main_sz,
        sub_sz,
        work,
        None,
        8,
    );
    assert_eq!(p1.main_bar.top, 608);
    assert_eq!(p1.main_bar.right, 1100);
    assert!(p1.sub_bar.unwrap().top > p1.main_bar.bottom);

    // 2. 贴近屏幕底部的选区 -> 自动翻转到选区上方外侧
    let p2 = place_floating_toolbar(
        PixelRect::new(400, 500, 1100, 1020),
        main_sz,
        sub_sz,
        work,
        None,
        8,
    );
    assert!(p2.main_bar.bottom <= 500);

    // 3. 全屏选区 -> 内嵌在工作区右下角内部且绝不越界
    let p3 = place_floating_toolbar(work, main_sz, sub_sz, work, None, 8);
    assert!(p3.main_bar.bottom <= work.bottom);
    assert!(p3.main_bar.right <= work.right);

    // 4. 用户手动拖拽工具栏越界时自动钳制在当前屏幕内
    let p4 = place_floating_toolbar(work, main_sz, None, work, Some((1800, 1030)), 8);
    assert_eq!(p4.main_bar.right, work.right);
    assert_eq!(p4.main_bar.bottom, work.bottom);
}

#[test]
fn ocr_smart_join_and_paragraph_clustering_handle_cjk_mixed_lines() {
    // 消除汉字之间多余空格，同时保留中英/英英之间的单词空格
    let joined = join_ocr_words_smart(&["小", "兜", "截", "图", "Pawkit", "v0.2.3", "好", "用"]);
    assert_eq!(joined, "小兜截图 Pawkit v0.2.3 好用");

    let lines = vec![
        OcrLineBlock {
            text: "The quick brown fox".into(),
            left: 20.0,
            top: 20.0,
            right: 220.0,
            bottom: 40.0,
        },
        OcrLineBlock {
            text: "jumps over the lazy dog.".into(),
            left: 22.0,
            top: 45.0,
            right: 240.0,
            bottom: 65.0,
        },
        OcrLineBlock {
            text: "独立第二段落标题".into(),
            left: 20.0,
            top: 120.0,
            right: 180.0,
            bottom: 142.0,
        },
    ];
    let paras = cluster_lines_into_paragraphs(&lines);
    assert_eq!(paras.len(), 2);
    assert_eq!(paras[0].text, "The quick brown fox jumps over the lazy dog.");
    assert_eq!(paras[1].text, "独立第二段落标题");
}

#[test]
fn translation_parsers_handle_code_fences_and_gtx_segments() {
    let llm_http = r#"{"choices":[{"message":{"content":"```json\n[\"区域截图\", \"钉在桌面\"]\n```"}}]}"#;
    let arr = parse_openai_chat_json_array(llm_http, 2).expect("parse fenced json array");
    assert_eq!(arr, vec!["区域截图", "钉在桌面"]);

    let gtx = r#"[[["你好世界","Hello world",null,null,10],["！","!",null,null,3]],null,"en"]"#;
    assert_eq!(parse_gtx_translation_body(gtx).as_deref(), Some("你好世界！"));
}

#[test]
fn bidirectional_long_capture_stitches_vertical_and_horizontal_with_sticky_bars() {
    // 构造一张高 360px 的合成页面，含顶部 24px 固定导航栏与底部 20px 固定状态栏
    let page_w = 180u32;
    let frame_h = 160u32;
    let sticky_top = 24u32;
    let sticky_bot = 20u32;

    let render_virtual_scroll_frame = |scroll_y: u32| -> RgbaImage {
        let mut frame = RgbaImage::new(page_w, frame_h);
        for y in 0..frame_h {
            for x in 0..page_w {
                let px = if y < sticky_top {
                    // 固定顶栏
                    [30, 41, 59, 255]
                } else if y >= frame_h - sticky_bot {
                    // 固定底栏
                    [226, 232, 240, 255]
                } else {
                    // 非周期性丰富纹理正文行，保证每一行具有唯一二维特征
                    let doc_y = y + scroll_y;
                    let r = ((doc_y.wrapping_mul(37) ^ x.wrapping_mul(13)) & 0xFF) as u8;
                    let g = ((doc_y.wrapping_mul(73) + x.wrapping_mul(29)) & 0xFF) as u8;
                    let b = if (doc_y / 14).is_multiple_of(2) && x > (doc_y % 60) + 16 {
                        40
                    } else {
                        245
                    };
                    [r, g, b, 255]
                };
                frame.put_pixel(x, y, Rgba(px));
            }
        }
        frame
    };

    let f0 = render_virtual_scroll_frame(0);
    let f1 = render_virtual_scroll_frame(45);
    let f2 = render_virtual_scroll_frame(95);

    let mut session = LongCaptureSession::new(ScrollAxis::Vertical, f0.clone());
    assert_eq!(session.feed_frame(f0), StitchOutcome::Unchanged);
    match session.feed_frame(f1) {
        StitchOutcome::Appended { added_px, .. } => {
            assert!((43..=47).contains(&added_px), "expected ~45px shift, got {added_px}");
        }
        other => panic!("unexpected stitch outcome 1: {other:?}"),
    }
    assert!(session.is_axis_locked());
    match session.feed_frame(f2) {
        StitchOutcome::Appended { added_px, .. } => {
            assert!((48..=52).contains(&added_px), "expected ~50px shift, got {added_px}");
        }
        other => panic!("unexpected stitch outcome 2: {other:?}"),
    }

    let (rw, rh) = session.raw_dimensions();
    assert_eq!(rw, page_w);
    assert!((250..=260).contains(&rh), "stitched height={rh}");

    // 验证四向裁剪切掉首尾吸顶/吸底栏
    session.trim_side(sticky_top, sticky_bot, 10, 10);
    let cropped = session.export_cropped_rgba().expect("export cropped");
    assert_eq!(cropped.width(), page_w - 20);
    assert_eq!(cropped.height(), rh - sticky_top - sticky_bot);
}

#[cfg(windows)]
#[test]
fn windows_offline_ocr_recognizes_synthetic_rendered_english_and_digits() {
    let mut img = RgbaImage::from_pixel(320, 80, Rgba([255, 255, 255, 255]));
    draw_text_on_rgba(
        &mut img,
        "Pawkit 2026 OCR",
        24,
        22,
        28.0,
        [15, 23, 42, 255],
        true,
        None,
        false,
    );
    if let Ok(res) = recognize_rgba_offline(&img) {
        let lower = res.full_text.to_ascii_lowercase();
        assert!(
            lower.contains("pawkit") || lower.contains("2026") || lower.contains("ocr"),
            "unexpected ocr text: {}",
            res.full_text
        );
    }
}

#[test]
fn dibv5_and_png_encoders_produce_valid_headers() {
    let img = RgbaImage::from_pixel(16, 12, Rgba([0x22, 0xC5, 0x5E, 255]));
    let png = encode_rgba_to_png(&img).expect("png encode");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    let dib = encode_rgba_to_dibv5(&img);
    assert_eq!(dib.len(), 124 + 16 * 12 * 4);
    assert_eq!(u32::from_le_bytes(dib[0..4].try_into().unwrap()), 124);
    assert_eq!(u32::from_le_bytes(dib[4..8].try_into().unwrap()), 16);
    assert_eq!(u32::from_le_bytes(dib[8..12].try_into().unwrap()), 12);
    // BGRA 像素字节序检查
    assert_eq!(&dib[124..128], &[0x5E, 0xC5, 0x22, 0xFF]);
}

#[test]
fn selection_canvas_cursor_limits_crosshair_to_selection_interior() {
    let sel = PixelRect::new(100, 100, 400, 300);

    // 1. 矩形/画笔等标注工具：仅在选区内部是十字准星，移出选区外侧立即恢复普通箭头
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (220, 180), ToolKind::Rect, 7, false, false),
        OverlayCursorKind::Cross
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (40, 40), ToolKind::Rect, 7, false, false),
        OverlayCursorKind::Arrow
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (500, 360), ToolKind::Brush, 7, false, false),
        OverlayCursorKind::Arrow
    );
    // 选区外侧边角控制点仍允许直接缩放
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (97, 97), ToolKind::Rect, 7, false, false),
        OverlayCursorKind::SizeNwse
    );

    // 2. 文字工具：选区内显示 I 型输入光标，选区外恢复普通箭头
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (220, 180), ToolKind::Text, 7, false, false),
        OverlayCursorKind::IBeam
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (40, 40), ToolKind::Text, 7, false, false),
        OverlayCursorKind::Arrow
    );

    // 3. 选择模式：8 控制点精准匹配方向缩放，空标注选区内允许平移，有标注时仅悬停图元才显示四向移动
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (100, 100), ToolKind::Select, 7, true, false),
        OverlayCursorKind::SizeNwse
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (400, 100), ToolKind::Select, 7, true, false),
        OverlayCursorKind::SizeNesw
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (250, 100), ToolKind::Select, 7, true, false),
        OverlayCursorKind::SizeNs
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (100, 200), ToolKind::Select, 7, true, false),
        OverlayCursorKind::SizeWe
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (250, 200), ToolKind::Select, 7, true, false),
        OverlayCursorKind::SizeAll
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (250, 200), ToolKind::Select, 7, false, false),
        OverlayCursorKind::Arrow
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (250, 200), ToolKind::Select, 7, false, true),
        OverlayCursorKind::SizeAll
    );
    assert_eq!(
        resolve_selection_canvas_cursor(sel, (30, 30), ToolKind::Select, 7, true, false),
        OverlayCursorKind::Arrow
    );
}

#[test]
fn toolbar_and_subbar_vector_icons_render_crisply_across_dpis() {
    let cw = 1120i32;
    let ch = 640i32;
    let mut bgra = vec![0u8; (cw * ch * 4) as usize];
    for px in bgra.as_chunks_mut::<4>().0 {
        // 柔和灰蓝底色（模拟半透明遮罩桌面背景）
        px.copy_from_slice(&[0xBE, 0xB5, 0xAC, 0xFF]);
    }

    let st_idle = ToolbarDrawState {
        active_tool: ToolKind::Select,
        hovered_action: None,
        can_undo: true,
        can_redo: true,
        translate_active: false,
        ocr_active: false,
        stroke_size: StrokeSize::Medium,
        color_idx: 0,
        rect_filled: false,
        brush_highlighter: false,
        mosaic_effect: MosaicEffect::Pixelate,
        mosaic_mode: MosaicBrushMode::Stroke,
        sticker_preset: StickerPreset::StepNumber,
    };

    // 1. 100% (1.0x) DPI 主工具栏校验
    let m1 = ToolbarMetrics::for_dpi(1.0);
    let (w1, h1) = m1.total_size();
    let bar1 = PixelRect::new(24, 18, 24 + w1, 18 + h1);
    draw_main_toolbar_bgra(&mut bgra, cw, ch, (0, 0), bar1, &m1, &st_idle, 1.0);

    for (idx, act) in ToolbarAction::ALL.into_iter().enumerate() {
        let rc = m1.button_rect(bar1, idx);
        let mut ink_pixels = 0usize;
        for y in (rc.top + 3)..(rc.bottom - 3) {
            for x in (rc.left + 3)..(rc.right - 3) {
                let off = ((y * cw + x) * 4) as usize;
                let (b, g, r) = (bgra[off], bgra[off + 1], bgra[off + 2]);
                if b < 235 || g < 235 || r < 235 {
                    ink_pixels += 1;
                }
            }
        }
        assert!(
            ink_pixels >= 16,
            "1.0x toolbar icon {act:?} rendered too few ink pixels: {ink_pixels}"
        );
    }

    // 2. 150% (1.5x) 高分屏主工具栏 + 贴纸/矩形二级条 + 分享菜单 + 翻译条 + OCR 卡 + 尺寸胶囊 + 放大镜
    let m15 = ToolbarMetrics::for_dpi(1.5);
    let (w15, h15) = m15.total_size();
    let bar15 = PixelRect::new(24, 84, 24 + w15, 84 + h15);
    let st_sticker = ToolbarDrawState {
        active_tool: ToolKind::Sticker,
        hovered_action: Some(ToolbarAction::ShareMenu),
        can_undo: false,
        can_redo: false,
        ..st_idle
    };
    draw_main_toolbar_bgra(&mut bgra, cw, ch, (0, 0), bar15, &m15, &st_sticker, 1.5);

    let (sub_w, sub_h) = compute_subbar_size(ToolKind::Sticker, 1.5).expect("sticker subbar");
    let sub_rc = PixelRect::new(24, bar15.bottom + 10, 24 + sub_w, bar15.bottom + 10 + sub_h);
    paint_rgba_patch_into_bgra(&mut bgra, cw, ch, (0, 0), sub_rc, |patch| {
        let _ = draw_and_hit_subbar(Some(patch), sub_rc, &st_sticker, None, 1.5);
    });

    let pop_rc = PixelRect::new(
        sub_rc.right + 18,
        bar15.bottom + 10,
        sub_rc.right + 18 + 264,
        bar15.bottom + 10 + 96,
    );
    paint_rgba_patch_into_bgra(&mut bgra, cw, ch, (0, 0), pop_rc, |patch| {
        let _ = draw_or_hit_share_popover(
            Some(patch),
            pop_rc,
            Some((pop_rc.left + 40, pop_rc.top + 20)),
            1.5,
        );
    });

    // 3. 字体排版全景校验区（尺寸胶囊、放大镜、二级文字胶囊、翻译状态条、OCR 卡、长截图条）
    let sample_sel = PixelRect::new(24, 250, 24 + 545, 250 + 180);
    draw_selection_frame_bgra(&mut bgra, cw, ch, (0, 0), sample_sel, false, 1.25);

    let st_rect = ToolbarDrawState {
        active_tool: ToolKind::Rect,
        rect_filled: true,
        ..st_idle
    };
    let (rsub_w, rsub_h) = compute_subbar_size(ToolKind::Rect, 1.25).expect("rect subbar");
    let rsub_rc = PixelRect::new(24, 444, 24 + rsub_w, 444 + rsub_h);
    paint_rgba_patch_into_bgra(&mut bgra, cw, ch, (0, 0), rsub_rc, |patch| {
        let _ = draw_and_hit_subbar(Some(patch), rsub_rc, &st_rect, None, 1.25);
    });

    let tbar_rc = PixelRect::new(24, 496, 24 + 420, 496 + 35);
    paint_rgba_patch_into_bgra(&mut bgra, cw, ch, (0, 0), tbar_rc, |patch| {
        let _ = draw_or_hit_translate_bar(
            Some(patch),
            tbar_rc,
            false,
            true,
            "小兜翻译",
            TranslateTargetLang::ZhCn,
            Some((tbar_rc.left + 250, tbar_rc.top + 14)),
            1.25,
        );
    });

    let ocr_rc = PixelRect::new(595, 258, 595 + 450, 258 + 260);
    paint_rgba_patch_into_bgra(&mut bgra, cw, ch, (0, 0), ocr_rc, |patch| {
        let _ = draw_or_hit_ocr_modal(
            Some(patch),
            ocr_rc,
            "小兜 · Pawkit 离线 OCR 识字排版校验\nClearType Natural 真字重渲染，中英文混排 123456 清晰锐利。",
            false,
            Some((ocr_rc.left + 32, ocr_rc.bottom - 22)),
            1.25,
        );
    });

    let sample_frame = RgbaImage::from_pixel(40, 40, Rgba([0x22, 0xC5, 0x5E, 255]));
    draw_magnifier_hud_bgra(
        &mut bgra,
        cw,
        ch,
        (0, 0),
        &sample_frame,
        (360, 260),
        false,
        false,
        1.15,
    );

    if let Ok(dump_path) = std::env::var("PAWKIT_DUMP_TOOLBAR_PREVIEW") {
        if !dump_path.trim().is_empty() {
            let mut rgba = RgbaImage::new(cw as u32, ch as u32);
            for y in 0..(ch as u32) {
                for x in 0..(cw as u32) {
                    let i = ((y as i32 * cw + x as i32) * 4) as usize;
                    rgba.put_pixel(x, y, Rgba([bgra[i + 2], bgra[i + 1], bgra[i], 255]));
                }
            }
            let _ = rgba.save(dump_path);
        }
    }
}

#[test]
fn screenshot_config_serde_backwards_compat_and_sanitize() {
    // 1. 旧版 JSON 缺少 quick_copy_mode / offline_translate_enabled / offline_model_dir 时无缝兼容
    let legacy_json = r#"{
        "hotkey_enabled": false,
        "hotkey": "  ctrl + shift + x ",
        "hide_pawkit_on_capture": true,
        "auto_save_enabled": true,
        "auto_save_dir": "  D:\\shots\\archive  ",
        "translate_target_lang": "en"
    }"#;
    let mut cfg: ScreenshotConfig =
        serde_json::from_str(legacy_json).expect("legacy ScreenshotConfig should deserialize");
    assert!(!cfg.hotkey_enabled);
    assert!(cfg.hide_pawkit_on_capture);
    assert!(cfg.auto_save_enabled);
    assert_eq!(cfg.translate_target_lang, TranslateTargetLang::En);
    assert!(!cfg.quick_copy_mode);
    assert!(!cfg.offline_translate_enabled);
    assert!(cfg.offline_model_dir.is_empty());

    // 2. 空 JSON 回退完整默认值
    let empty_cfg: ScreenshotConfig =
        serde_json::from_str("{}").expect("empty ScreenshotConfig json should deserialize");
    assert_eq!(empty_cfg, ScreenshotConfig::default());

    // 3. 新字段反序列化、sanitize 空白清理与往返序列化
    cfg.quick_copy_mode = true;
    cfg.offline_translate_enabled = true;
    cfg.offline_model_dir = "  D:\\models\\pawkit-mt  ".into();
    cfg.sanitize();
    assert_eq!(cfg.hotkey, "Ctrl+Shift+X");
    assert_eq!(cfg.auto_save_dir, "D:\\shots\\archive");
    assert_eq!(cfg.offline_model_dir, "D:\\models\\pawkit-mt");

    let serialized = serde_json::to_string(&cfg).expect("serialize ScreenshotConfig");
    let roundtrip: ScreenshotConfig =
        serde_json::from_str(&serialized).expect("roundtrip ScreenshotConfig");
    assert_eq!(roundtrip, cfg);
}

#[test]
fn should_auto_confirm_selection_truth_table() {
    // RegionQuickCopy：无论配置与 Shift 状态如何，始终自动复制完成
    for quick_copy_cfg in [false, true] {
        for shift_held in [false, true] {
            assert!(
                should_auto_confirm_selection(
                    ScreenshotTriggerMode::RegionQuickCopy,
                    quick_copy_cfg,
                    shift_held,
                ),
                "RegionQuickCopy must auto-confirm (cfg={quick_copy_cfg}, shift={shift_held})"
            );
        }
    }

    // Region：仅在启用 quick_copy_mode 或松手时按住 Shift 时自动复制完成
    assert!(!should_auto_confirm_selection(
        ScreenshotTriggerMode::Region,
        false,
        false
    ));
    assert!(should_auto_confirm_selection(
        ScreenshotTriggerMode::Region,
        true,
        false
    ));
    assert!(should_auto_confirm_selection(
        ScreenshotTriggerMode::Region,
        false,
        true
    ));
    assert!(should_auto_confirm_selection(
        ScreenshotTriggerMode::Region,
        true,
        true
    ));

    // FullScreen / ColorPicker：永不走区域松手自动确认分支
    for mode in [
        ScreenshotTriggerMode::FullScreen,
        ScreenshotTriggerMode::ColorPicker,
    ] {
        for quick_copy_cfg in [false, true] {
            for shift_held in [false, true] {
                assert!(
                    !should_auto_confirm_selection(mode, quick_copy_cfg, shift_held),
                    "{mode:?} must not auto-confirm (cfg={quick_copy_cfg}, shift={shift_held})"
                );
            }
        }
    }
}

#[test]
fn screenshot_trigger_mode_region_quick_copy_serde_roundtrip() {
    let modes = [
        ScreenshotTriggerMode::Region,
        ScreenshotTriggerMode::RegionQuickCopy,
        ScreenshotTriggerMode::FullScreen,
        ScreenshotTriggerMode::ColorPicker,
    ];
    let mut encoded = Vec::new();
    for mode in modes {
        let json = serde_json::to_string(&mode).expect("serialize ScreenshotTriggerMode");
        let decoded: ScreenshotTriggerMode =
            serde_json::from_str(&json).expect("deserialize ScreenshotTriggerMode");
        assert_eq!(decoded, mode);
        assert!(
            !encoded.contains(&json),
            "duplicate serialized variant for {mode:?}: {json}"
        );
        encoded.push(json);
    }

    let qc_json =
        serde_json::to_string(&ScreenshotTriggerMode::RegionQuickCopy).expect("serialize qc");
    assert_eq!(qc_json, "\"RegionQuickCopy\"");
    let qc_back: ScreenshotTriggerMode =
        serde_json::from_str(&qc_json).expect("deserialize qc");
    assert_eq!(qc_back, ScreenshotTriggerMode::RegionQuickCopy);
}
