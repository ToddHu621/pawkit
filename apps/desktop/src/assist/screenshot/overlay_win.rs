//! Win32 Per-Monitor DPI V2 全屏截图与取色交互遮罩窗（`PawkitScreenshotOverlay`）。
//!
//! 串联能力：
//! - 悬停顶层窗口自动吸附（单击截整窗、拖拽自由框选）、8 控制点缩放、方向键 `1px` 微调；
//! - `11×11` 放大镜准星（`C` 键一键复制色值，`Shift` 切换 `HEX / RGB`）与独立屏幕取色器模式；
//! - 可拖动 18 键三段式悬浮工具栏 + 二级属性条 + 7 大矢量/打码工具 + 指针点选二次编辑 + 撤销/重做；
//! - 原生 `ImmSetCompositionWindow` 中文输入法候选框精准跟随的内联文字批注（点击完成/贴图/保存前自动提交未落笔文字）；
//! - 异步非阻塞离线 OCR 浮层、原位屏幕翻译叠层，以及基于 `SetWindowRgn` 选区镂空的双向滚动长截图与四向裁剪。

use super::annotations::{
    apply_handle_resize, hit_test_selection, AnnotationHistory, AnnotationItem, AnnotationShape,
    MosaicBrushMode, MosaicEffect, ResizeHandle, SelectionHit, StickerPreset, StickerStamp,
    StrokeSize, ToolKind, PALETTE_COLORS,
};
use super::canvas::{
    composite_selection_rgba, draw_text_on_rgba, measure_text_px, place_floating_toolbar,
    TranslatedPaintBlock,
};
use super::capture::{
    capture_virtual_subrect_live, hit_test_snappable_window, PixelRect, VirtualScreenFrame,
};
use super::clipboard_out::{
    copy_rgba_to_clipboard, copy_text_to_clipboard, default_screenshot_filename,
    prompt_save_screenshot_dialog, save_rgba_to_path, save_rgba_to_staging_shelf_dir,
};
use super::long_capture::{inject_auto_scroll_wheel, LongCaptureSession, ScrollAxis, StitchOutcome};
use super::ocr_win::{recognize_rgba_offline, OcrResultData};
use super::overlay_ui::{
    compute_subbar_size, draw_and_hit_subbar, draw_hollow_rect_bgra,
    draw_long_capture_preview_and_bar, draw_magnifier_hud_bgra, draw_main_toolbar_bgra,
    draw_or_hit_ocr_modal, draw_or_hit_share_popover, draw_or_hit_translate_bar,
    draw_selection_frame_bgra, hit_or_paint_long_bar, paint_rgba_patch_into_bgra,
    resolve_selection_canvas_cursor, LongBarAction, OverlayCursorKind, SmartPopupHit, SubbarHit,
    ToolbarAction, ToolbarDrawState, ToolbarMetrics,
};
use super::pin_window::spawn_pin_window;
use super::translate::{
    recognize_and_translate_rgba_with_opts, translate_ocr_paragraphs, ScreenTranslationOutput,
    TranslateTargetLang,
};
use super::{ScreenshotConfig, ScreenshotEvent, ScreenshotTriggerMode};
use crate::assist::ai_quota::AiQuotaConfig;
use image::RgbaImage;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

pub struct OverlayLaunchParams {
    pub frame: VirtualScreenFrame,
    pub mode: ScreenshotTriggerMode,
    pub config: ScreenshotConfig,
    pub ai_config: AiQuotaConfig,
    pub prev_foreground_hwnd: isize,
    pub event_tx: Sender<ScreenshotEvent>,
    pub wake_ui: Arc<dyn Fn() + Send + Sync>,
}

/// 判断完成初始选区（自由拉框松手或单击悬停吸附窗口）后是否跳过编辑工具栏、立即复制并退出。
pub(super) fn should_auto_confirm_selection(
    mode: ScreenshotTriggerMode,
    quick_copy_cfg: bool,
    shift_held: bool,
) -> bool {
    mode == ScreenshotTriggerMode::RegionQuickCopy
        || (mode == ScreenshotTriggerMode::Region && (quick_copy_cfg || shift_held))
}

#[cfg(not(windows))]
pub fn run_overlay_session(_params: OverlayLaunchParams) {}

#[cfg(windows)]
pub fn run_overlay_session(params: OverlayLaunchParams) {
    win_overlay::run(params);
}

#[cfg(windows)]
mod win_overlay {
    use super::*;
    use windows::core::w;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CombineRgn, CreateCompatibleDC, CreateDIBSection, CreateRectRgn,
        DeleteDC, DeleteObject, EndPaint, HRGN, InvalidateRect, PAINTSTRUCT, RGN_DIFF,
        SelectObject, SetWindowRgn, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{
        AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId,
    };
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Input::Ime::{
        ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE,
        VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_UP,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    const WM_OVERLAY_ASYNC_DONE: u32 = WM_APP + 51;
    const TIMER_LONG_SAMPLE: usize = 0x811;
    const TIMER_LONG_AUTOSCROLL: usize = 0x812;

    enum AsyncResultPayload {
        Ocr {
            gen: u64,
            res: Result<OcrResultData, String>,
        },
        Translate {
            gen: u64,
            res: Result<ScreenTranslationOutput, String>,
        },
    }

    #[derive(Clone, Copy, PartialEq)]
    enum DragState {
        None,
        CreatingSelection { anchor: (i32, i32), moved: bool },
        MovingSelection { start_cursor: (i32, i32), initial: PixelRect },
        ResizingSelection {
            handle: ResizeHandle,
            start_cursor: (i32, i32),
            initial: PixelRect,
        },
        DraggingToolbar {
            start_cursor: (i32, i32),
            initial_pos: (i32, i32),
        },
        MovingAnnotation { last_cursor: (f32, f32) },
        DrawingAnnotation { start: (f32, f32) },
    }

    struct InlineTextDraft {
        pos: (f32, f32),
        text: String,
        high_surrogate: Option<u16>,
    }

    struct OverlayState {
        params: OverlayLaunchParams,
        v_origin: (i32, i32),
        vw: i32,
        vh: i32,
        base_bgra: Vec<u8>,
        dimmed_bgra: Vec<u8>,
        back_dc: windows::Win32::Graphics::Gdi::HDC,
        back_dib: windows::Win32::Graphics::Gdi::HBITMAP,
        back_old: windows::Win32::Graphics::Gdi::HGDIOBJ,
        back_bits: *mut u8,

        cursor: (i32, i32),
        show_rgb_decimal: bool,
        snapped_window: Option<PixelRect>,
        selection: Option<PixelRect>,
        drag: DragState,

        active_tool: ToolKind,
        hovered_toolbar: Option<ToolbarAction>,
        hovered_subbar: Option<SubbarHit>,
        hovered_smart_popup: Option<SmartPopupHit>,
        hovered_long_action: Option<LongBarAction>,
        toolbar_manual_pos: Option<(i32, i32)>,
        stroke_size: StrokeSize,
        color_idx: usize,
        rect_filled: bool,
        brush_highlighter: bool,
        mosaic_effect: MosaicEffect,
        mosaic_mode: MosaicBrushMode,
        sticker_preset: StickerPreset,

        history: AnnotationHistory,
        draft_item: Option<AnnotationItem>,
        text_draft: Option<InlineTextDraft>,
        share_menu_open: bool,

        // 缓存当前选区叠加完标注/原位翻译后的 BGRA 局部图像，避免鼠标移动重复合成
        cached_crop_dirty: bool,
        cached_crop_rgba: Option<RgbaImage>,

        // 异步离线 OCR 与原位屏幕翻译
        async_gen: u64,
        async_inbox: Arc<Mutex<Vec<AsyncResultPayload>>>,
        ocr_loading: bool,
        ocr_modal_open: bool,
        ocr_result: Option<OcrResultData>,
        translate_loading: bool,
        translate_showing: bool,
        translate_target: TranslateTargetLang,
        translate_result: Option<ScreenTranslationOutput>,

        // 双向滚动长截图状态
        long_session: Option<LongCaptureSession>,
    }

    pub(super) fn run(params: OverlayLaunchParams) {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let bounds = params.frame.bounds;
            let vw = bounds.width();
            let vh = bounds.height();
            if vw <= 0 || vh <= 0 {
                return;
            }

            let screen_dc = windows::Win32::Graphics::Gdi::GetDC(None);
            if screen_dc.is_invalid() {
                return;
            }
            let back_dc = CreateCompatibleDC(screen_dc);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: vw,
                    biHeight: -vh,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut raw_bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(back_dib) =
                CreateDIBSection(back_dc, &bmi, DIB_RGB_COLORS, &mut raw_bits, None, 0)
            else {
                let _ = DeleteDC(back_dc);
                let _ = windows::Win32::Graphics::Gdi::ReleaseDC(None, screen_dc);
                return;
            };
            let _ = windows::Win32::Graphics::Gdi::ReleaseDC(None, screen_dc);
            if back_dib.is_invalid() || raw_bits.is_null() {
                if !back_dib.is_invalid() {
                    let _ = DeleteObject(back_dib);
                }
                let _ = DeleteDC(back_dc);
                return;
            }
            let back_old = SelectObject(back_dc, back_dib);

            let total_bytes = (vw as usize) * (vh as usize) * 4;
            let mut base_bgra = vec![0u8; total_bytes];
            let mut dimmed_bgra = vec![0u8; total_bytes];
            for ((dst_b, dst_d), src_px) in base_bgra
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(dimmed_bgra.as_chunks_mut::<4>().0.iter_mut())
                .zip(params.frame.rgba.as_raw().as_chunks::<4>().0)
            {
                dst_b[0] = src_px[2];
                dst_b[1] = src_px[1];
                dst_b[2] = src_px[0];
                dst_b[3] = 255;

                dst_d[0] = ((u16::from(src_px[2]) * 135) / 255) as u8;
                dst_d[1] = ((u16::from(src_px[1]) * 135) / 255) as u8;
                dst_d[2] = ((u16::from(src_px[0]) * 135) / 255) as u8;
                dst_d[3] = 255;
            }

            // 全屏快截模式：无需遮罩交互，直接复制全屏（或当前鼠标所在显示器）并秒退！
            if params.mode == ScreenshotTriggerMode::FullScreen {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let mon = params.frame.monitor_at((pt.x, pt.y));
                if let Some(crop) = params.frame.crop_rect(mon.bounds) {
                    finalize_copy_and_autosave(&params, &crop);
                }
                let _ = SelectObject(back_dc, back_old);
                let _ = DeleteObject(back_dib);
                let _ = DeleteDC(back_dc);
                return;
            }

            let mut init_pt = POINT::default();
            let _ = GetCursorPos(&mut init_pt);
            let snapped = if params.mode == ScreenshotTriggerMode::ColorPicker {
                None
            } else {
                hit_test_snappable_window(&params.frame.windows, (init_pt.x, init_pt.y), bounds)
                    .map(|w| w.rect)
            };

            let translate_target = params.config.translate_target_lang;
            let mut state = Box::new(OverlayState {
                params,
                v_origin: (bounds.left, bounds.top),
                vw,
                vh,
                base_bgra,
                dimmed_bgra,
                back_dc,
                back_dib,
                back_old,
                back_bits: raw_bits as *mut u8,
                cursor: (init_pt.x, init_pt.y),
                show_rgb_decimal: false,
                snapped_window: snapped,
                selection: None,
                drag: DragState::None,
                active_tool: ToolKind::Select,
                hovered_toolbar: None,
                hovered_subbar: None,
                hovered_smart_popup: None,
                hovered_long_action: None,
                toolbar_manual_pos: None,
                stroke_size: StrokeSize::Medium,
                color_idx: 0,
                rect_filled: false,
                brush_highlighter: false,
                mosaic_effect: MosaicEffect::Pixelate,
                mosaic_mode: MosaicBrushMode::Stroke,
                sticker_preset: StickerPreset::StepNumber,
                history: AnnotationHistory::default(),
                draft_item: None,
                text_draft: None,
                share_menu_open: false,
                cached_crop_dirty: true,
                cached_crop_rgba: None,
                async_gen: 1,
                async_inbox: Arc::new(Mutex::new(Vec::new())),
                ocr_loading: false,
                ocr_modal_open: false,
                ocr_result: None,
                translate_loading: false,
                translate_showing: false,
                translate_target,
                translate_result: None,
                long_session: None,
            });
            state.rebuild_backbuffer();

            let Ok(module) = GetModuleHandleW(None) else {
                cleanup_gdi(&mut state);
                return;
            };
            let hinst = HINSTANCE(module.0);
            let class_name = w!("PawkitScreenshotOverlay");
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(overlay_wndproc),
                hInstance: hinst,
                hCursor: HCURSOR::default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let prev_fg = state.params.prev_foreground_hwnd;
            let state_ptr = Box::into_raw(state);
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name,
                w!("小兜区域截图"),
                WS_POPUP,
                bounds.left,
                bounds.top,
                vw,
                vh,
                None,
                None,
                hinst,
                None,
            ) else {
                let mut st = Box::from_raw(state_ptr);
                cleanup_gdi(&mut st);
                return;
            };

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let mut st = Box::from_raw(state_ptr);
            cleanup_gdi(&mut st);
            restore_foreground_window(prev_fg);
        }
    }

    unsafe fn cleanup_gdi(st: &mut OverlayState) {
        if !st.back_dc.is_invalid() {
            let _ = SelectObject(st.back_dc, st.back_old);
            if !st.back_dib.is_invalid() {
                let _ = DeleteObject(st.back_dib);
            }
            let _ = DeleteDC(st.back_dc);
        }
    }

    unsafe fn restore_foreground_window(prev_hwnd_raw: isize) {
        if prev_hwnd_raw == 0 {
            return;
        }
        let target = HWND(prev_hwnd_raw as *mut _);
        if !IsWindow(target).as_bool()
            || !IsWindowVisible(target).as_bool()
            || IsIconic(target).as_bool()
        {
            return;
        }

        let mut target_pid: u32 = 0;
        let target_tid = GetWindowThreadProcessId(target, Some(&mut target_pid));
        if target_tid == 0 || target_pid == 0 || target_pid == GetCurrentProcessId() {
            return;
        }

        let _ = SetForegroundWindow(target);
        if GetForegroundWindow() == target {
            return;
        }

        let cur_tid = GetCurrentThreadId();
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() && !IsHungAppWindow(fg).as_bool() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };

        let attached_fg = if fg_tid != 0 && fg_tid != cur_tid {
            AttachThreadInput(cur_tid, fg_tid, true).as_bool()
        } else {
            false
        };
        let attached_target =
            if target_tid != cur_tid && target_tid != fg_tid && !IsHungAppWindow(target).as_bool() {
                AttachThreadInput(cur_tid, target_tid, true).as_bool()
            } else {
                false
            };

        let _ = BringWindowToTop(target);
        let _ = SetForegroundWindow(target);

        if attached_target {
            let _ = AttachThreadInput(cur_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }

    fn finalize_copy_and_autosave(params: &OverlayLaunchParams, rgba: &RgbaImage) {
        let mut auto_saved: Option<PathBuf> = None;
        if params.config.auto_save_enabled {
            let dir = if params.config.auto_save_dir.trim().is_empty() {
                pawkit_core::fs_util::config_dir().join("screenshots")
            } else {
                PathBuf::from(params.config.auto_save_dir.trim())
            };
            let target = dir.join(default_screenshot_filename("png"));
            if let Ok(saved) = save_rgba_to_path(rgba, &target) {
                auto_saved = Some(saved);
            }
        }
        if copy_rgba_to_clipboard(rgba).is_ok() {
            let _ = params.event_tx.send(ScreenshotEvent::CopiedToClipboard {
                width: rgba.width(),
                height: rgba.height(),
                auto_saved,
            });
            (params.wake_ui)();
        }
    }

    impl OverlayState {
        fn dpi_scale_for_rect(&self, rc: PixelRect) -> f32 {
            let center = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
            (self.params.frame.monitor_at(center).dpi as f32 / 96.0).clamp(1.0, 3.0)
        }

        fn dpi_scale_at_cursor(&self) -> f32 {
            (self.params.frame.monitor_at(self.cursor).dpi as f32 / 96.0).clamp(1.0, 3.0)
        }

        fn current_toolbar_draw_state(&self) -> ToolbarDrawState {
            ToolbarDrawState {
                active_tool: self.active_tool,
                hovered_action: self.hovered_toolbar,
                can_undo: self.history.can_undo(),
                can_redo: self.history.can_redo(),
                translate_active: self.translate_loading || self.translate_result.is_some(),
                ocr_active: self.ocr_modal_open,
                stroke_size: self.stroke_size,
                color_idx: self.color_idx,
                rect_filled: self.rect_filled,
                brush_highlighter: self.brush_highlighter,
                mosaic_effect: self.mosaic_effect,
                mosaic_mode: self.mosaic_mode,
                sticker_preset: self.sticker_preset,
            }
        }

        /// 判断指定屏幕坐标是否命中任意悬浮 UI 面板（工具栏、二级条、分享菜单、OCR/翻译/长截图栏）。
        fn point_in_overlay_ui(&self, pt: (i32, i32)) -> bool {
            let Some(sel) = self.selection else {
                return false;
            };
            if self.long_session.is_some() {
                let (preview_rc, bar_rc) = self.long_capture_rects(sel);
                return preview_rc.contains(pt) || bar_rc.contains(pt);
            }
            if matches!(
                self.drag,
                DragState::CreatingSelection { .. }
                    | DragState::ResizingSelection { .. }
                    | DragState::MovingSelection { .. }
            ) {
                return false;
            }
            let s = self.dpi_scale_for_rect(sel);
            let (metrics, main_bar, sub_bar) = self.toolbar_layout(sel);
            if main_bar.contains(pt) || sub_bar.is_some_and(|sb| sb.contains(pt)) {
                return true;
            }
            if self.share_menu_open && self.share_popover_rect(main_bar, &metrics, s).contains(pt) {
                return true;
            }
            if self.ocr_modal_open && self.ocr_modal_rect(sel).contains(pt) {
                return true;
            }
            if (self.translate_loading || self.translate_result.is_some())
                && self.translate_bar_rect(sel).contains(pt)
            {
                return true;
            }
            false
        }

        /// 解析当前鼠标点位的语境感知光标形态：
        /// 仅在取色/初始框选阶段或「选区内部使用绘制工具」时显示十字准星，悬浮栏/弹层/选区外一律恢复为箭头、手型或缩放光标。
        fn resolve_cursor(&self, pt: (i32, i32)) -> OverlayCursorKind {
            match self.drag {
                DragState::CreatingSelection { .. } | DragState::DrawingAnnotation { .. } => {
                    return OverlayCursorKind::Cross;
                }
                DragState::MovingSelection { .. }
                | DragState::DraggingToolbar { .. }
                | DragState::MovingAnnotation { .. } => {
                    return OverlayCursorKind::SizeAll;
                }
                DragState::ResizingSelection { handle, .. } => {
                    return OverlayCursorKind::for_resize_handle(handle);
                }
                DragState::None => {}
            }

            if self.params.mode == ScreenshotTriggerMode::ColorPicker || self.selection.is_none() {
                return OverlayCursorKind::Cross;
            }

            let Some(sel) = self.selection else {
                return OverlayCursorKind::Arrow;
            };
            let s = self.dpi_scale_for_rect(sel);

            if let Some(lc) = &self.long_session {
                let (_, bar_rc) = self.long_capture_rects(sel);
                if bar_rc.contains(pt)
                    && hit_or_paint_long_bar(None, bar_rc, lc, Some(pt), s).is_some()
                {
                    return OverlayCursorKind::Hand;
                }
                return OverlayCursorKind::Arrow;
            }

            // 悬浮 UI 控件优先级最高：无论当前是否处于矩形/画笔等标注模式，移到工具栏/弹层立即切回手型或箭头
            let (metrics, main_bar, sub_bar) = self.toolbar_layout(sel);

            if self.share_menu_open {
                let pop_rc = self.share_popover_rect(main_bar, &metrics, s);
                if pop_rc.contains(pt) {
                    return if draw_or_hit_share_popover(None, pop_rc, Some(pt), s).is_some() {
                        OverlayCursorKind::Hand
                    } else {
                        OverlayCursorKind::Arrow
                    };
                }
            }

            if self.ocr_modal_open {
                let mrc = self.ocr_modal_rect(sel);
                if mrc.contains(pt) {
                    let txt = self.ocr_result.as_ref().map_or("", |r| r.full_text.as_str());
                    return if draw_or_hit_ocr_modal(None, mrc, txt, self.ocr_loading, Some(pt), s)
                        .is_some()
                    {
                        OverlayCursorKind::Hand
                    } else {
                        OverlayCursorKind::Arrow
                    };
                }
            }

            if self.translate_loading || self.translate_result.is_some() {
                let tbar = self.translate_bar_rect(sel);
                if tbar.contains(pt) {
                    return if draw_or_hit_translate_bar(
                        None,
                        tbar,
                        self.translate_loading,
                        self.translate_showing,
                        "",
                        self.translate_target,
                        Some(pt),
                        s,
                    )
                    .is_some()
                    {
                        OverlayCursorKind::Hand
                    } else {
                        OverlayCursorKind::Arrow
                    };
                }
            }

            if main_bar.contains(pt) {
                return match metrics.hit_test(main_bar, pt) {
                    Some(Err(())) => OverlayCursorKind::SizeAll,
                    Some(Ok(act)) => {
                        let disabled = (act == ToolbarAction::Undo && !self.history.can_undo())
                            || (act == ToolbarAction::Redo && !self.history.can_redo());
                        if disabled {
                            OverlayCursorKind::Arrow
                        } else {
                            OverlayCursorKind::Hand
                        }
                    }
                    None => OverlayCursorKind::Arrow,
                };
            }

            if let Some(sb) = sub_bar {
                if sb.contains(pt) {
                    let draw_st = self.current_toolbar_draw_state();
                    return if draw_and_hit_subbar(None, sb, &draw_st, Some(pt), s).is_some() {
                        OverlayCursorKind::Hand
                    } else {
                        OverlayCursorKind::Arrow
                    };
                }
            }

            let grab_r = (7.0 * s).round() as i32;
            let hovering_ann = self.active_tool == ToolKind::Select
                && sel.contains(pt)
                && self
                    .history
                    .hit_test_at((pt.0 as f32, pt.1 as f32), s)
                    .is_some();
            resolve_selection_canvas_cursor(
                sel,
                pt,
                self.active_tool,
                grab_r,
                self.history.is_empty(),
                hovering_ann,
            )
        }

        unsafe fn apply_cursor_for_point(&self, pt: (i32, i32)) {
            let icon = match self.resolve_cursor(pt) {
                OverlayCursorKind::Arrow => IDC_ARROW,
                OverlayCursorKind::Hand => IDC_HAND,
                OverlayCursorKind::Cross => IDC_CROSS,
                OverlayCursorKind::IBeam => IDC_IBEAM,
                OverlayCursorKind::SizeAll => IDC_SIZEALL,
                OverlayCursorKind::SizeNwse => IDC_SIZENWSE,
                OverlayCursorKind::SizeNesw => IDC_SIZENESW,
                OverlayCursorKind::SizeNs => IDC_SIZENS,
                OverlayCursorKind::SizeWe => IDC_SIZEWE,
            };
            if let Ok(cur) = LoadCursorW(None, icon) {
                let _ = SetCursor(cur);
            }
        }

        unsafe fn sync_cursor_live(&self) {
            let mut pt = POINT::default();
            let pos = if GetCursorPos(&mut pt).is_ok() {
                (pt.x, pt.y)
            } else {
                self.cursor
            };
            self.apply_cursor_for_point(pos);
        }

        fn toolbar_layout(&self, sel: PixelRect) -> (ToolbarMetrics, PixelRect, Option<PixelRect>) {
            let s = self.dpi_scale_for_rect(sel);
            let metrics = ToolbarMetrics::for_dpi(s);
            let mon = self
                .params
                .frame
                .monitor_at(((sel.left + sel.right) / 2, sel.bottom));
            let sub_sz = compute_subbar_size(self.active_tool, s);
            let placed = place_floating_toolbar(
                sel,
                metrics.total_size(),
                sub_sz,
                mon.work_area,
                self.toolbar_manual_pos,
                (8.0 * s) as i32,
            );
            (metrics, placed.main_bar, placed.sub_bar)
        }

        fn ocr_modal_rect(&self, sel: PixelRect) -> PixelRect {
            let s = self.dpi_scale_for_rect(sel);
            let mon = self
                .params
                .frame
                .monitor_at(((sel.left + sel.right) / 2, (sel.top + sel.bottom) / 2));
            let mw = (360.0 * s).round() as i32;
            let mh = (230.0 * s).round() as i32;
            let gap = (10.0 * s) as i32;
            let x = if sel.right + gap + mw <= mon.work_area.right {
                sel.right + gap
            } else if sel.left - gap - mw >= mon.work_area.left {
                sel.left - gap - mw
            } else {
                (mon.work_area.left + (mon.work_area.width() - mw) / 2).max(mon.work_area.left)
            };
            let y = sel
                .top
                .clamp(mon.work_area.top + 8, (mon.work_area.bottom - mh - 8).max(mon.work_area.top));
            PixelRect::new(x, y, x + mw, y + mh)
        }

        fn translate_bar_rect(&self, sel: PixelRect) -> PixelRect {
            let s = self.dpi_scale_for_rect(sel);
            let mon = self.params.frame.monitor_at((sel.left, sel.top));
            let bw = (336.0 * s).round() as i32;
            let bh = (28.0 * s).round() as i32;
            let x = (sel.right - bw).clamp(
                mon.work_area.left + 6,
                (mon.work_area.right - bw - 6).max(mon.work_area.left),
            );
            let y = if sel.top - bh - 6 >= mon.work_area.top {
                sel.top - bh - 5
            } else {
                sel.top + 6
            };
            PixelRect::new(x, y, x + bw, y + bh)
        }

        fn share_popover_rect(&self, main_bar: PixelRect, metrics: &ToolbarMetrics, s: f32) -> PixelRect {
            let btn = metrics.button_rect(main_bar, 15);
            let pw = (176.0 * s).round() as i32;
            let ph = (64.0 * s).round() as i32;
            let x = (btn.left + btn.width() / 2 - pw / 2)
                .clamp(self.v_origin.0 + 6, self.v_origin.0 + self.vw - pw - 6);
            let y = if main_bar.top - ph - 6 >= self.v_origin.1 {
                main_bar.top - ph - 5
            } else {
                main_bar.bottom + 5
            };
            PixelRect::new(x, y, x + pw, y + ph)
        }

        fn long_capture_rects(&self, sel: PixelRect) -> (PixelRect, PixelRect) {
            let s = self.dpi_scale_for_rect(sel);
            let mon = self
                .params
                .frame
                .monitor_at(((sel.left + sel.right) / 2, (sel.top + sel.bottom) / 2));
            let pw = (210.0 * s).round() as i32;
            let ph = (320.0 * s).round().min((mon.work_area.height() - 60) as f32) as i32;
            let gap = (12.0 * s) as i32;
            let px = if sel.right + gap + pw <= mon.work_area.right {
                sel.right + gap
            } else if sel.left - gap - pw >= mon.work_area.left {
                sel.left - gap - pw
            } else {
                mon.work_area.right - pw - 8
            };
            let py = sel
                .top
                .clamp(mon.work_area.top + 8, (mon.work_area.bottom - ph - 48).max(mon.work_area.top));
            let preview_rc = PixelRect::new(px, py, px + pw, py + ph);

            let bw = (620.0 * s).round().min((mon.work_area.width() - 16) as f32) as i32;
            let bh = (36.0 * s).round() as i32;
            let bx = (sel.right - bw).clamp(
                mon.work_area.left + 8,
                (mon.work_area.right - bw - 8).max(mon.work_area.left),
            );
            let by = if sel.bottom + gap + bh <= mon.work_area.bottom {
                sel.bottom + gap
            } else if sel.top - gap - bh >= mon.work_area.top {
                sel.top - gap - bh
            } else {
                mon.work_area.bottom - bh - 8
            };
            let bar_rc = PixelRect::new(bx, by, bx + bw, by + bh);
            (preview_rc, bar_rc)
        }

        fn commit_active_text_draft(&mut self) {
            let Some(draft) = self.text_draft.take() else {
                return;
            };
            let trimmed = draft.text.trim_end_matches(['\r', '\n']);
            if trimmed.trim().is_empty() {
                return;
            }
            self.history.push(AnnotationItem {
                id: 0,
                color: PALETTE_COLORS[self.color_idx],
                size: self.stroke_size,
                shape: AnnotationShape::Text {
                    pos: draft.pos,
                    text: trimmed.to_string(),
                },
            });
            self.cached_crop_dirty = true;
        }

        fn active_translated_blocks(&self) -> Option<&[TranslatedPaintBlock]> {
            if self.translate_showing {
                self.translate_result.as_ref().map(|r| r.blocks.as_slice())
            } else {
                None
            }
        }

        /// 生成用于导出（剪贴板/另存为/贴图/分享）的最终纯净高清 `RgbaImage`（不含任何选中虚线框）。
        fn export_final_rgba(&mut self) -> Option<RgbaImage> {
            self.commit_active_text_draft();
            if let Some(lc) = &self.long_session {
                return lc.export_cropped_rgba();
            }
            let sel = self.selection?;
            let s = self.dpi_scale_for_rect(sel);
            composite_selection_rgba(
                &self.params.frame,
                sel,
                self.history.items(),
                None,
                None,
                self.active_translated_blocks(),
                s,
            )
        }

        fn invalidate_async_tasks(&mut self) {
            self.async_gen = self.async_gen.wrapping_add(1);
            self.ocr_loading = false;
            self.translate_loading = false;
            self.translate_showing = false;
            self.translate_result = None;
            self.ocr_result = None;
            self.ocr_modal_open = false;
            self.share_menu_open = false;
            self.cached_crop_dirty = true;
        }

        unsafe fn rebuild_backbuffer(&mut self) {
            let byte_len = (self.vw as usize) * (self.vh as usize) * 4;
            let dst = std::slice::from_raw_parts_mut(self.back_bits, byte_len);

            // 1. 铺设暗化全屏底片
            dst.copy_from_slice(&self.dimmed_bgra);

            // 独立取色模式：直接展示原亮度底片 + 11×11 放大镜
            if self.params.mode == ScreenshotTriggerMode::ColorPicker {
                dst.copy_from_slice(&self.base_bgra);
                draw_magnifier_hud_bgra(
                    dst,
                    self.vw,
                    self.vh,
                    self.v_origin,
                    &self.params.frame.rgba,
                    self.cursor,
                    self.show_rgb_decimal,
                    true,
                    self.dpi_scale_at_cursor(),
                );
                return;
            }

            // 2. 长截图模式：选区内部已通过 SetWindowRgn 镂空透出真实窗口，外围绘制绿框、预览卡与控制栏
            if let (Some(sel), Some(lc)) = (self.selection, &self.long_session) {
                let s = self.dpi_scale_for_rect(sel);
                draw_hollow_rect_bgra(
                    dst,
                    self.vw,
                    self.vh,
                    self.v_origin,
                    PixelRect::new(sel.left - 3, sel.top - 3, sel.right + 3, sel.bottom + 3),
                    3,
                    [0x5E, 0xC5, 0x22],
                );
                let (preview_rc, bar_rc) = self.long_capture_rects(sel);
                draw_long_capture_preview_and_bar(
                    dst,
                    self.vw,
                    self.vh,
                    self.v_origin,
                    preview_rc,
                    bar_rc,
                    lc,
                    Some(self.cursor),
                    s,
                );
                return;
            }

            // 3. 确定当前高亮视窗（正式选区 或 悬停自动吸附窗口）
            let (active_rect, is_snap) = if let Some(sel) = self.selection {
                (Some(sel), false)
            } else {
                (self.snapped_window, true)
            };

            if let Some(rc) = active_rect {
                let s = self.dpi_scale_for_rect(rc);
                let has_overlay_layers = !is_snap
                    && (!self.history.is_empty()
                        || self.draft_item.is_some()
                        || self.active_translated_blocks().is_some());

                if has_overlay_layers {
                    if self.cached_crop_dirty || self.cached_crop_rgba.is_none() {
                        self.cached_crop_rgba = composite_selection_rgba(
                            &self.params.frame,
                            rc,
                            self.history.items(),
                            self.draft_item.as_ref(),
                            self.history.selected_id,
                            self.active_translated_blocks(),
                            s,
                        );
                        self.cached_crop_dirty = false;
                    }
                    if let Some(crop) = &self.cached_crop_rgba {
                        blit_rgba_crop_to_bgra(dst, self.vw, self.vh, self.v_origin, rc.left, rc.top, crop);
                    }
                } else {
                    copy_bright_subrect_bgra(&self.base_bgra, dst, self.vw, self.vh, self.v_origin, rc);
                }

                // 正在内联输入文字时实时渲染编辑框与光标
                if let Some(td) = &self.text_draft {
                    let font_px = self.stroke_size.font_px(s);
                    let display = format!("{}|", td.text);
                    let (tw, th) = measure_text_px(&display, font_px, true);
                    let box_rc = PixelRect::new(
                        td.pos.0 as i32 - 4,
                        td.pos.1 as i32 - 3,
                        td.pos.0 as i32 + tw as i32 + 12,
                        td.pos.1 as i32 + th as i32 + 8,
                    );
                    let col = PALETTE_COLORS[self.color_idx];
                    paint_rgba_patch_into_bgra(dst, self.vw, self.vh, self.v_origin, box_rc, |patch| {
                        draw_text_on_rgba(patch, &display, 4, 3, font_px, col, true, None, true);
                    });
                    draw_hollow_rect_bgra(dst, self.vw, self.vh, self.v_origin, box_rc, 1, [0x5E, 0xC5, 0x22]);
                }

                draw_selection_frame_bgra(dst, self.vw, self.vh, self.v_origin, rc, is_snap, s);
            }

            // 4. 未定框、正在拉框或微调控制点时，显示 11×11 像素放大镜与取色准星
            let show_magnifier = self.selection.is_none()
                || matches!(
                    self.drag,
                    DragState::CreatingSelection { .. } | DragState::ResizingSelection { .. }
                );
            if show_magnifier {
                draw_magnifier_hud_bgra(
                    dst,
                    self.vw,
                    self.vh,
                    self.v_origin,
                    &self.params.frame.rgba,
                    self.cursor,
                    self.show_rgb_decimal,
                    false,
                    self.dpi_scale_at_cursor(),
                );
            }

            // 5. 选区已确定且不处于拖框态时，绘制悬浮工具栏、二级属性条及智能浮层
            if let Some(sel) = self.selection {
                if !matches!(
                    self.drag,
                    DragState::CreatingSelection { .. }
                        | DragState::ResizingSelection { .. }
                        | DragState::MovingSelection { .. }
                ) {
                    let s = self.dpi_scale_for_rect(sel);
                    let (metrics, main_bar, sub_bar) = self.toolbar_layout(sel);
                    let draw_st = self.current_toolbar_draw_state();
                    let hover_pt = Some(self.cursor);
                    draw_main_toolbar_bgra(
                        dst,
                        self.vw,
                        self.vh,
                        self.v_origin,
                        main_bar,
                        &metrics,
                        &draw_st,
                        s,
                    );
                    if let Some(sb) = sub_bar {
                        paint_rgba_patch_into_bgra(dst, self.vw, self.vh, self.v_origin, sb, |patch| {
                            let _ = draw_and_hit_subbar(Some(patch), sb, &draw_st, hover_pt, s);
                        });
                    }

                    if self.share_menu_open {
                        let pop_rc = self.share_popover_rect(main_bar, &metrics, s);
                        paint_rgba_patch_into_bgra(
                            dst,
                            self.vw,
                            self.vh,
                            self.v_origin,
                            pop_rc,
                            |patch| {
                                let _ = draw_or_hit_share_popover(Some(patch), pop_rc, hover_pt, s);
                            },
                        );
                    }

                    if self.translate_loading || self.translate_result.is_some() {
                        let tbar = self.translate_bar_rect(sel);
                        let eng = self
                            .translate_result
                            .as_ref()
                            .map_or("小兜翻译", |r| r.engine_label.as_str());
                        let loading = self.translate_loading;
                        let showing = self.translate_showing;
                        let lang = self.translate_target;
                        paint_rgba_patch_into_bgra(
                            dst,
                            self.vw,
                            self.vh,
                            self.v_origin,
                            tbar,
                            |patch| {
                                let _ = draw_or_hit_translate_bar(
                                    Some(patch),
                                    tbar,
                                    loading,
                                    showing,
                                    eng,
                                    lang,
                                    hover_pt,
                                    s,
                                );
                            },
                        );
                    }

                    if self.ocr_modal_open {
                        let mrc = self.ocr_modal_rect(sel);
                        let txt = self
                            .ocr_result
                            .as_ref()
                            .map_or("", |r| r.full_text.as_str());
                        let loading = self.ocr_loading;
                        paint_rgba_patch_into_bgra(
                            dst,
                            self.vw,
                            self.vh,
                            self.v_origin,
                            mrc,
                            |patch| {
                                let _ = draw_or_hit_ocr_modal(
                                    Some(patch),
                                    mrc,
                                    txt,
                                    loading,
                                    hover_pt,
                                    s,
                                );
                            },
                        );
                    }
                }
            }
        }

        unsafe fn trigger_repaint(&mut self, hwnd: HWND) {
            self.rebuild_backbuffer();
            let _ = InvalidateRect(hwnd, None, false);
        }

        unsafe fn enter_long_capture(&mut self, hwnd: HWND) {
            let Some(sel) = self.selection else {
                return;
            };
            if sel.width() < 48 || sel.height() < 48 {
                return;
            }
            self.commit_active_text_draft();
            let Some(first_crop) = self.params.frame.crop_rect(sel) else {
                return;
            };

            // 在全屏遮罩窗上精确挖空选区内部，使底层真实滚动窗口露出并直接接收鼠标滚轮事件
            let full_rgn = CreateRectRgn(0, 0, self.vw, self.vh);
            let hx0 = (sel.left - self.v_origin.0).clamp(0, self.vw);
            let hy0 = (sel.top - self.v_origin.1).clamp(0, self.vh);
            let hx1 = (sel.right - self.v_origin.0).clamp(0, self.vw);
            let hy1 = (sel.bottom - self.v_origin.1).clamp(0, self.vh);
            let hole_rgn = CreateRectRgn(hx0, hy0, hx1, hy1);
            let _ = CombineRgn(full_rgn, full_rgn, hole_rgn, RGN_DIFF);
            let _ = DeleteObject(hole_rgn);
            if SetWindowRgn(hwnd, full_rgn, true) == 0 {
                let _ = DeleteObject(full_rgn);
            }

            self.long_session = Some(LongCaptureSession::new(ScrollAxis::Vertical, first_crop));
            let _ = SetTimer(hwnd, TIMER_LONG_SAMPLE, 95, None);
            let _ = SetTimer(hwnd, TIMER_LONG_AUTOSCROLL, 175, None);
            self.trigger_repaint(hwnd);
        }

        unsafe fn exit_long_capture_to_normal(&mut self, hwnd: HWND) {
            let _ = KillTimer(hwnd, TIMER_LONG_SAMPLE);
            let _ = KillTimer(hwnd, TIMER_LONG_AUTOSCROLL);
            self.long_session = None;
            let _ = SetWindowRgn(hwnd, HRGN::default(), true);
            self.trigger_repaint(hwnd);
        }

        fn start_async_ocr(&mut self, hwnd: HWND) {
            let Some(sel) = self.selection else {
                return;
            };
            self.commit_active_text_draft();
            let s = self.dpi_scale_for_rect(sel);
            let Some(crop) = composite_selection_rgba(
                &self.params.frame,
                sel,
                self.history.items(),
                None,
                None,
                None,
                s,
            ) else {
                return;
            };
            self.async_gen = self.async_gen.wrapping_add(1);
            let req_gen = self.async_gen;
            self.ocr_loading = true;
            self.ocr_modal_open = true;
            self.share_menu_open = false;

            let inbox = self.async_inbox.clone();
            let hwnd_raw = hwnd.0 as isize;
            let _ = std::thread::Builder::new()
                .name("pawkit-shot-ocr".into())
                .spawn(move || {
                    let res = recognize_rgba_offline(&crop);
                    inbox
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(AsyncResultPayload::Ocr { gen: req_gen, res });
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_raw as *mut _),
                            WM_OVERLAY_ASYNC_DONE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
        }

        fn start_async_translate(&mut self, hwnd: HWND, reuse_existing_ocr: bool) {
            let Some(sel) = self.selection else {
                return;
            };
            self.commit_active_text_draft();
            let s = self.dpi_scale_for_rect(sel);
            let offline_enabled = self.params.config.offline_translate_enabled;
            let offline_model_dir = self.params.config.offline_model_dir.clone();
            let existing_ocr = if reuse_existing_ocr && !offline_enabled {
                self.ocr_result.clone()
            } else {
                None
            };
            let crop_opt = if existing_ocr.is_none() {
                composite_selection_rgba(
                    &self.params.frame,
                    sel,
                    self.history.items(),
                    None,
                    None,
                    None,
                    s,
                )
            } else {
                None
            };
            if existing_ocr.is_none() && crop_opt.is_none() {
                return;
            }

            self.async_gen = self.async_gen.wrapping_add(1);
            let req_gen = self.async_gen;
            self.translate_loading = true;
            self.share_menu_open = false;
            let lang = self.translate_target;
            let ai_cfg = self.params.ai_config.clone();
            let inbox = self.async_inbox.clone();
            let hwnd_raw = hwnd.0 as isize;

            let _ = std::thread::Builder::new()
                .name("pawkit-shot-translate".into())
                .spawn(move || {
                    let res = if let Some(ocr) = existing_ocr {
                        translate_ocr_paragraphs(ocr, lang, &ai_cfg)
                    } else if let Some(crop) = crop_opt {
                        recognize_and_translate_rgba_with_opts(
                            &crop,
                            lang,
                            &ai_cfg,
                            offline_enabled,
                            &offline_model_dir,
                        )
                    } else {
                        Err("无法提取选区画面".into())
                    };
                    inbox
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(AsyncResultPayload::Translate { gen: req_gen, res });
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_raw as *mut _),
                            WM_OVERLAY_ASYNC_DONE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
        }

        unsafe fn pick_current_pixel_color_and_close(&self, hwnd: HWND) {
            if let Some(rgba) = self.params.frame.sample_rgba(self.cursor) {
                let hex = format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]);
                let text = if self.show_rgb_decimal {
                    format!("rgb({}, {}, {})", rgba[0], rgba[1], rgba[2])
                } else {
                    hex.clone()
                };
                if copy_text_to_clipboard(&text).is_ok() {
                    let _ = self.params.event_tx.send(ScreenshotEvent::ColorPicked {
                        hex: text,
                        rgb: (rgba[0], rgba[1], rgba[2]),
                    });
                    (self.params.wake_ui)();
                }
            }
            let _ = DestroyWindow(hwnd);
        }

        unsafe fn handle_toolbar_action(&mut self, hwnd: HWND, act: ToolbarAction) {
            self.commit_active_text_draft();
            let was_share_open = self.share_menu_open;
            self.share_menu_open = false;
            match act {
                ToolbarAction::Tool(tk) => {
                    self.active_tool = if self.active_tool == tk && tk != ToolKind::Select {
                        ToolKind::Select
                    } else {
                        tk
                    };
                    if self.active_tool != ToolKind::Select {
                        self.history.selected_id = None;
                        self.cached_crop_dirty = true;
                    }
                    self.trigger_repaint(hwnd);
                    self.sync_cursor_live();
                }
                ToolbarAction::Ocr => {
                    if self.ocr_modal_open && !self.ocr_loading {
                        self.ocr_modal_open = false;
                        self.trigger_repaint(hwnd);
                    } else {
                        self.start_async_ocr(hwnd);
                        self.trigger_repaint(hwnd);
                    }
                    self.sync_cursor_live();
                }
                ToolbarAction::Translate => {
                    if self.translate_result.is_some() && !self.translate_loading {
                        self.translate_showing = !self.translate_showing;
                        self.cached_crop_dirty = true;
                        self.trigger_repaint(hwnd);
                    } else if !self.translate_loading {
                        self.start_async_translate(hwnd, self.ocr_result.is_some());
                        self.trigger_repaint(hwnd);
                    }
                    self.sync_cursor_live();
                }
                ToolbarAction::LongCapture => {
                    self.enter_long_capture(hwnd);
                    self.sync_cursor_live();
                }
                ToolbarAction::Undo => {
                    if self.history.undo() {
                        self.cached_crop_dirty = true;
                        self.trigger_repaint(hwnd);
                        self.sync_cursor_live();
                    }
                }
                ToolbarAction::Redo => {
                    if self.history.redo() {
                        self.cached_crop_dirty = true;
                        self.trigger_repaint(hwnd);
                        self.sync_cursor_live();
                    }
                }
                ToolbarAction::Save => {
                    if let Some(rgba) = self.export_final_rgba() {
                        let _ = ShowWindow(hwnd, SW_HIDE);
                        if let Some(path) = prompt_save_screenshot_dialog(None) {
                            if let Ok(saved) = save_rgba_to_path(&rgba, &path) {
                                let _ = self.params.event_tx.send(ScreenshotEvent::SavedToFile(saved));
                                (self.params.wake_ui)();
                            }
                            let _ = DestroyWindow(hwnd);
                        } else {
                            let _ = ShowWindow(hwnd, SW_SHOW);
                            let _ = SetForegroundWindow(hwnd);
                            self.sync_cursor_live();
                        }
                    }
                }
                ToolbarAction::Pin => {
                    if let (Some(sel), Some(rgba)) = (self.selection, self.export_final_rgba()) {
                        let tx = self.params.event_tx.clone();
                        let wake = self.params.wake_ui.clone();
                        let _ = spawn_pin_window(rgba, sel, tx, wake);
                        let _ = DestroyWindow(hwnd);
                    }
                }
                ToolbarAction::ShareMenu => {
                    self.share_menu_open = !was_share_open;
                    self.trigger_repaint(hwnd);
                    self.sync_cursor_live();
                }
                ToolbarAction::Cancel => {
                    let _ = DestroyWindow(hwnd);
                }
                ToolbarAction::Confirm => {
                    if let Some(rgba) = self.export_final_rgba() {
                        finalize_copy_and_autosave(&self.params, &rgba);
                    }
                    let _ = DestroyWindow(hwnd);
                }
            }
        }

        unsafe fn handle_smart_popup_hit(&mut self, hwnd: HWND, hit: SmartPopupHit) {
            match hit {
                SmartPopupHit::CopyOcrText => {
                    if let Some(ocr) = &self.ocr_result {
                        if !ocr.full_text.is_empty() && copy_text_to_clipboard(&ocr.full_text).is_ok() {
                            let _ = self.params.event_tx.send(ScreenshotEvent::OcrCopied {
                                char_count: ocr.full_text.chars().count(),
                            });
                            (self.params.wake_ui)();
                            let _ = DestroyWindow(hwnd);
                        }
                    }
                }
                SmartPopupHit::TranslateFromOcr => {
                    self.ocr_modal_open = false;
                    self.start_async_translate(hwnd, true);
                    self.trigger_repaint(hwnd);
                }
                SmartPopupHit::CloseOcrModal => {
                    self.ocr_modal_open = false;
                    self.trigger_repaint(hwnd);
                }
                SmartPopupHit::ToggleTranslatedView => {
                    self.translate_showing = !self.translate_showing;
                    self.cached_crop_dirty = true;
                    self.trigger_repaint(hwnd);
                }
                SmartPopupHit::CopyTranslatedText => {
                    if let Some(tr) = &self.translate_result {
                        if copy_text_to_clipboard(&tr.full_translated).is_ok() {
                            let _ = self.params.event_tx.send(ScreenshotEvent::Notice {
                                title: "已复制屏幕翻译译文".into(),
                                body: String::new(),
                            });
                            (self.params.wake_ui)();
                        }
                    }
                }
                SmartPopupHit::CycleTranslateLang => {
                    self.translate_target = match self.translate_target {
                        TranslateTargetLang::ZhCn => TranslateTargetLang::En,
                        TranslateTargetLang::En => TranslateTargetLang::Ja,
                        TranslateTargetLang::Ja => TranslateTargetLang::Ko,
                        TranslateTargetLang::Ko => TranslateTargetLang::ZhCn,
                    };
                    self.start_async_translate(hwnd, self.ocr_result.is_some());
                    self.trigger_repaint(hwnd);
                }
                SmartPopupHit::ShareNative => {
                    self.share_menu_open = false;
                    if let Some(rgba) = self.export_final_rgba() {
                        if let Ok(staged) = save_rgba_to_staging_shelf_dir(&rgba) {
                            let _ = self.params.event_tx.send(ScreenshotEvent::ShareFile(staged));
                            (self.params.wake_ui)();
                        }
                    }
                    let _ = DestroyWindow(hwnd);
                }
                SmartPopupHit::ShareToYarnShelf => {
                    self.share_menu_open = false;
                    if let Some(rgba) = self.export_final_rgba() {
                        if let Ok(staged) = save_rgba_to_staging_shelf_dir(&rgba) {
                            let _ = self.params.event_tx.send(ScreenshotEvent::AddToShelf(staged));
                            (self.params.wake_ui)();
                        }
                    }
                    let _ = DestroyWindow(hwnd);
                }
            }
        }

        unsafe fn update_ime_position(&self, hwnd: HWND, pos: (f32, f32)) {
            let himc = ImmGetContext(hwnd);
            if !himc.is_invalid() {
                let cf = COMPOSITIONFORM {
                    dwStyle: CFS_POINT,
                    ptCurrentPos: POINT {
                        x: (pos.0 as i32 - self.v_origin.0).max(0),
                        y: (pos.1 as i32 - self.v_origin.1 + 4).max(0),
                    },
                    rcArea: RECT::default(),
                };
                let _ = ImmSetCompositionWindow(himc, &cf);
                let _ = ImmReleaseContext(hwnd, himc);
            }
        }
    }

    fn copy_bright_subrect_bgra(
        src_bgra: &[u8],
        dst_bgra: &mut [u8],
        vw: i32,
        vh: i32,
        v_origin: (i32, i32),
        rc: PixelRect,
    ) {
        let x0 = (rc.left - v_origin.0).clamp(0, vw) as usize;
        let y0 = (rc.top - v_origin.1).clamp(0, vh) as usize;
        let x1 = (rc.right - v_origin.0).clamp(0, vw) as usize;
        let y1 = (rc.bottom - v_origin.1).clamp(0, vh) as usize;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let row_bytes = (x1 - x0) * 4;
        for y in y0..y1 {
            let off = (y * (vw as usize) + x0) * 4;
            dst_bgra[off..off + row_bytes].copy_from_slice(&src_bgra[off..off + row_bytes]);
        }
    }

    fn blit_rgba_crop_to_bgra(
        dst_bgra: &mut [u8],
        vw: i32,
        vh: i32,
        v_origin: (i32, i32),
        dst_left: i32,
        dst_top: i32,
        crop: &RgbaImage,
    ) {
        let cw = crop.width() as i32;
        let ch = crop.height() as i32;
        for ry in 0..ch {
            let py = dst_top + ry - v_origin.1;
            if py < 0 || py >= vh {
                continue;
            }
            let dst_row = (py as usize) * (vw as usize) * 4;
            for rx in 0..cw {
                let px = dst_left + rx - v_origin.0;
                if px < 0 || px >= vw {
                    continue;
                }
                let p = crop.get_pixel(rx as u32, ry as u32).0;
                let idx = dst_row + (px as usize) * 4;
                dst_bgra[idx] = p[2];
                dst_bgra[idx + 1] = p[1];
                dst_bgra[idx + 2] = p[0];
                dst_bgra[idx + 3] = 255;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_draft_annotation(
        tool: ToolKind,
        start: (f32, f32),
        curr: (f32, f32),
        shift_held: bool,
        color: [u8; 4],
        size: StrokeSize,
        rect_filled: bool,
        mosaic_effect: MosaicEffect,
    ) -> Option<AnnotationItem> {
        let end = if shift_held && matches!(tool, ToolKind::Rect | ToolKind::Ellipse) {
            let dx = curr.0 - start.0;
            let dy = curr.1 - start.1;
            let side = dx.abs().max(dy.abs());
            (start.0 + side.copysign(dx), start.1 + side.copysign(dy))
        } else {
            curr
        };
        let shape = match tool {
            ToolKind::Rect => AnnotationShape::Rect {
                start,
                end,
                filled_highlight: rect_filled,
            },
            ToolKind::Ellipse => AnnotationShape::Ellipse { start, end },
            ToolKind::Arrow => AnnotationShape::Arrow { start, end },
            ToolKind::Mosaic => AnnotationShape::MosaicBox {
                start,
                end,
                effect: mosaic_effect,
            },
            _ => return None,
        };
        Some(AnnotationItem {
            id: u64::MAX,
            color,
            size,
            shape,
        })
    }

    unsafe extern "system" fn overlay_wndproc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        if msg == WM_ERASEBKGND {
            return LRESULT(1);
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let st = &mut *ptr;

        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let rc = ps.rcPaint;
                let w = (rc.right - rc.left).max(0);
                let h = (rc.bottom - rc.top).max(0);
                if w > 0 && h > 0 {
                    let _ = BitBlt(hdc, rc.left, rc.top, w, h, st.back_dc, rc.left, rc.top, SRCCOPY);
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let hit_area = (lp.0 as u32) & 0xFFFF;
                if hit_area != HTCLIENT {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
                let mut pt = POINT::default();
                let pos = if GetCursorPos(&mut pt).is_ok() {
                    st.cursor = (pt.x, pt.y);
                    st.cursor
                } else {
                    st.cursor
                };
                st.apply_cursor_for_point(pos);
                LRESULT(1)
            }
            WM_MOUSEMOVE => {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_err() {
                    return LRESULT(0);
                }
                st.cursor = (pt.x, pt.y);
                let shift_held = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;

                if st.params.mode == ScreenshotTriggerMode::ColorPicker {
                    st.trigger_repaint(hwnd);
                    return LRESULT(0);
                }
                if let (Some(sel), Some(lc)) = (st.selection, &st.long_session) {
                    let (_, bar_rc) = st.long_capture_rects(sel);
                    let s = st.dpi_scale_for_rect(sel);
                    let next_long = hit_or_paint_long_bar(None, bar_rc, lc, Some(st.cursor), s);
                    if next_long != st.hovered_long_action {
                        st.hovered_long_action = next_long;
                        st.trigger_repaint(hwnd);
                    }
                    st.apply_cursor_for_point(st.cursor);
                    return LRESULT(0);
                }

                match st.drag {
                    DragState::None => {
                        if let Some(sel) = st.selection {
                            let s = st.dpi_scale_for_rect(sel);
                            let (metrics, main_bar, sub_bar) = st.toolbar_layout(sel);
                            let next_hov = match metrics.hit_test(main_bar, st.cursor) {
                                Some(Ok(act)) => Some(act),
                                _ => None,
                            };
                            let draw_st = st.current_toolbar_draw_state();
                            let next_sub = sub_bar.and_then(|sb| {
                                sb.contains(st.cursor)
                                    .then(|| draw_and_hit_subbar(None, sb, &draw_st, Some(st.cursor), s))
                                    .flatten()
                            });
                            let next_smart = if st.share_menu_open {
                                let pop_rc = st.share_popover_rect(main_bar, &metrics, s);
                                draw_or_hit_share_popover(None, pop_rc, Some(st.cursor), s)
                            } else if st.ocr_modal_open {
                                let mrc = st.ocr_modal_rect(sel);
                                let txt = st.ocr_result.as_ref().map_or("", |r| r.full_text.as_str());
                                draw_or_hit_ocr_modal(
                                    None,
                                    mrc,
                                    txt,
                                    st.ocr_loading,
                                    Some(st.cursor),
                                    s,
                                )
                            } else if st.translate_loading || st.translate_result.is_some() {
                                let tbar = st.translate_bar_rect(sel);
                                draw_or_hit_translate_bar(
                                    None,
                                    tbar,
                                    st.translate_loading,
                                    st.translate_showing,
                                    "",
                                    st.translate_target,
                                    Some(st.cursor),
                                    s,
                                )
                            } else {
                                None
                            };
                            if next_hov != st.hovered_toolbar
                                || next_sub != st.hovered_subbar
                                || next_smart != st.hovered_smart_popup
                            {
                                st.hovered_toolbar = next_hov;
                                st.hovered_subbar = next_sub;
                                st.hovered_smart_popup = next_smart;
                                st.trigger_repaint(hwnd);
                            }
                            st.apply_cursor_for_point(st.cursor);
                        } else {
                            st.snapped_window = hit_test_snappable_window(
                                &st.params.frame.windows,
                                st.cursor,
                                st.params.frame.bounds,
                            )
                            .map(|w| w.rect);
                            st.trigger_repaint(hwnd);
                        }
                    }
                    DragState::CreatingSelection { anchor, ref mut moved } => {
                        if (st.cursor.0 - anchor.0).abs() > 3 || (st.cursor.1 - anchor.1).abs() > 3 {
                            *moved = true;
                        }
                        if *moved {
                            let mut rc = PixelRect::from_points(anchor, st.cursor);
                            if shift_held {
                                let side = rc.width().max(rc.height());
                                rc.right = rc.left + side;
                                rc.bottom = rc.top + side;
                            }
                            st.selection = rc.intersect(st.params.frame.bounds);
                        }
                        st.trigger_repaint(hwnd);
                    }
                    DragState::MovingSelection {
                        start_cursor,
                        initial,
                    } => {
                        let dx = st.cursor.0 - start_cursor.0;
                        let dy = st.cursor.1 - start_cursor.1;
                        st.selection =
                            Some(initial.translate(dx, dy).clamp_within(st.params.frame.bounds));
                        st.invalidate_async_tasks();
                        st.trigger_repaint(hwnd);
                    }
                    DragState::ResizingSelection {
                        handle,
                        start_cursor,
                        initial,
                    } => {
                        let dx = st.cursor.0 - start_cursor.0;
                        let dy = st.cursor.1 - start_cursor.1;
                        st.selection = Some(apply_handle_resize(
                            initial,
                            handle,
                            dx,
                            dy,
                            shift_held,
                            st.params.frame.bounds,
                        ));
                        st.invalidate_async_tasks();
                        st.trigger_repaint(hwnd);
                    }
                    DragState::DraggingToolbar {
                        start_cursor,
                        initial_pos,
                    } => {
                        st.toolbar_manual_pos = Some((
                            initial_pos.0 + (st.cursor.0 - start_cursor.0),
                            initial_pos.1 + (st.cursor.1 - start_cursor.1),
                        ));
                        st.trigger_repaint(hwnd);
                    }
                    DragState::MovingAnnotation { ref mut last_cursor } => {
                        let cur = (st.cursor.0 as f32, st.cursor.1 as f32);
                        let dx = cur.0 - last_cursor.0;
                        let dy = cur.1 - last_cursor.1;
                        *last_cursor = cur;
                        if st.history.drag_selected_by(dx, dy) {
                            st.cached_crop_dirty = true;
                            st.trigger_repaint(hwnd);
                        }
                    }
                    DragState::DrawingAnnotation { start } => {
                        let cur = (st.cursor.0 as f32, st.cursor.1 as f32);
                        match &mut st.draft_item {
                            Some(AnnotationItem {
                                shape:
                                    AnnotationShape::Brush { points, .. }
                                    | AnnotationShape::MosaicStroke { points, .. },
                                ..
                            }) => {
                                let push_pt = points.last().is_none_or(|&(lx, ly)| {
                                    (cur.0 - lx).hypot(cur.1 - ly) >= 2.0
                                });
                                if push_pt {
                                    points.push(cur);
                                }
                            }
                            _ => {
                                st.draft_item = build_draft_annotation(
                                    st.active_tool,
                                    start,
                                    cur,
                                    shift_held,
                                    PALETTE_COLORS[st.color_idx],
                                    st.stroke_size,
                                    st.rect_filled,
                                    st.mosaic_effect,
                                );
                            }
                        }
                        st.cached_crop_dirty = true;
                        st.trigger_repaint(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                st.cursor = (pt.x, pt.y);

                if st.params.mode == ScreenshotTriggerMode::ColorPicker {
                    st.pick_current_pixel_color_and_close(hwnd);
                    return LRESULT(0);
                }

                // 长截图控制栏点击
                if let Some(sel) = st.selection {
                    if st.long_session.is_some() {
                        let (_, bar_rc) = st.long_capture_rects(sel);
                        let s = st.dpi_scale_for_rect(sel);
                        let hit = st
                            .long_session
                            .as_ref()
                            .and_then(|lc| hit_or_paint_long_bar(None, bar_rc, lc, Some(st.cursor), s));
                        if let Some(act) = hit {
                            match act {
                                LongBarAction::ToggleAxis => {
                                    if let Some(lc) = &mut st.long_session {
                                        let next = lc.axis().toggle();
                                        lc.set_axis(next);
                                    }
                                    st.trigger_repaint(hwnd);
                                }
                                LongBarAction::ToggleAutoScroll => {
                                    if let Some(lc) = &mut st.long_session {
                                        lc.auto_scrolling = !lc.auto_scrolling;
                                    }
                                    st.trigger_repaint(hwnd);
                                }
                                LongBarAction::TrimTop => {
                                    let step = (sel.height() as u32 / 5).max(24);
                                    if let Some(lc) = &mut st.long_session {
                                        lc.trim_side(step, 0, 0, 0);
                                    }
                                    st.trigger_repaint(hwnd);
                                }
                                LongBarAction::TrimBottom => {
                                    let step = (sel.height() as u32 / 5).max(24);
                                    if let Some(lc) = &mut st.long_session {
                                        lc.trim_side(0, step, 0, 0);
                                    }
                                    st.trigger_repaint(hwnd);
                                }
                                LongBarAction::TrimLeft => {
                                    let step = (sel.width() as u32 / 5).max(24);
                                    if let Some(lc) = &mut st.long_session {
                                        lc.trim_side(0, 0, step, 0);
                                    }
                                    st.trigger_repaint(hwnd);
                                }
                                LongBarAction::TrimRight => {
                                    let step = (sel.width() as u32 / 5).max(24);
                                    if let Some(lc) = &mut st.long_session {
                                        lc.trim_side(0, 0, 0, step);
                                    }
                                    st.trigger_repaint(hwnd);
                                }
                                LongBarAction::ResetCrop => {
                                    if let Some(lc) = &mut st.long_session {
                                        lc.crop.reset();
                                    }
                                    st.trigger_repaint(hwnd);
                                }
                                LongBarAction::Save => {
                                    st.handle_toolbar_action(hwnd, ToolbarAction::Save);
                                }
                                LongBarAction::Pin => {
                                    st.handle_toolbar_action(hwnd, ToolbarAction::Pin);
                                }
                                LongBarAction::Cancel => {
                                    st.exit_long_capture_to_normal(hwnd);
                                }
                                LongBarAction::Confirm => {
                                    st.handle_toolbar_action(hwnd, ToolbarAction::Confirm);
                                }
                            }
                        }
                        return LRESULT(0);
                    }
                }

                // 已有选区时：优先检测浮层卡片、主工具栏、二级属性条
                if let Some(sel) = st.selection {
                    let s = st.dpi_scale_for_rect(sel);
                    let (metrics, main_bar, sub_bar) = st.toolbar_layout(sel);

                    if st.share_menu_open {
                        let pop_rc = st.share_popover_rect(main_bar, &metrics, s);
                        if let Some(hit) = draw_or_hit_share_popover(None, pop_rc, Some(st.cursor), s) {
                            st.handle_smart_popup_hit(hwnd, hit);
                            return LRESULT(0);
                        }
                        st.share_menu_open = false;
                    }

                    if st.ocr_modal_open {
                        let mrc = st.ocr_modal_rect(sel);
                        if mrc.contains(st.cursor) {
                            let txt = st.ocr_result.as_ref().map_or("", |r| r.full_text.as_str());
                            if let Some(hit) =
                                draw_or_hit_ocr_modal(None, mrc, txt, st.ocr_loading, Some(st.cursor), s)
                            {
                                st.handle_smart_popup_hit(hwnd, hit);
                            }
                            return LRESULT(0);
                        }
                    }

                    if st.translate_loading || st.translate_result.is_some() {
                        let tbar = st.translate_bar_rect(sel);
                        if tbar.contains(st.cursor) {
                            if let Some(hit) = draw_or_hit_translate_bar(
                                None,
                                tbar,
                                st.translate_loading,
                                st.translate_showing,
                                "",
                                st.translate_target,
                                Some(st.cursor),
                                s,
                            ) {
                                st.handle_smart_popup_hit(hwnd, hit);
                            }
                            return LRESULT(0);
                        }
                    }

                    if let Some(hit) = metrics.hit_test(main_bar, st.cursor) {
                        match hit {
                            Ok(act) => st.handle_toolbar_action(hwnd, act),
                            Err(()) => {
                                st.drag = DragState::DraggingToolbar {
                                    start_cursor: st.cursor,
                                    initial_pos: (main_bar.left, main_bar.top),
                                };
                                let _ = SetCapture(hwnd);
                            }
                        }
                        return LRESULT(0);
                    }

                    if let Some(sb) = sub_bar {
                        if sb.contains(st.cursor) {
                            let draw_st = ToolbarDrawState {
                                active_tool: st.active_tool,
                                hovered_action: None,
                                can_undo: false,
                                can_redo: false,
                                translate_active: false,
                                ocr_active: false,
                                stroke_size: st.stroke_size,
                                color_idx: st.color_idx,
                                rect_filled: st.rect_filled,
                                brush_highlighter: st.brush_highlighter,
                                mosaic_effect: st.mosaic_effect,
                                mosaic_mode: st.mosaic_mode,
                                sticker_preset: st.sticker_preset,
                            };
                            if let Some(sub_hit) =
                                draw_and_hit_subbar(None, sb, &draw_st, Some(st.cursor), s)
                            {
                                match sub_hit {
                                    SubbarHit::Size(sz) => {
                                        st.stroke_size = sz;
                                        if st.history.update_selected_style(None, Some(sz)) {
                                            st.cached_crop_dirty = true;
                                        }
                                    }
                                    SubbarHit::Color(idx) => {
                                        st.color_idx = idx;
                                        if st
                                            .history
                                            .update_selected_style(Some(PALETTE_COLORS[idx]), None)
                                        {
                                            st.cached_crop_dirty = true;
                                        }
                                    }
                                    SubbarHit::ToggleRectFill => st.rect_filled = !st.rect_filled,
                                    SubbarHit::ToggleHighlighter => {
                                        st.brush_highlighter = !st.brush_highlighter
                                    }
                                    SubbarHit::ToggleMosaicEffect => {
                                        st.mosaic_effect = match st.mosaic_effect {
                                            MosaicEffect::Pixelate => MosaicEffect::Blur,
                                            MosaicEffect::Blur => MosaicEffect::Pixelate,
                                        };
                                    }
                                    SubbarHit::ToggleMosaicMode => {
                                        st.mosaic_mode = match st.mosaic_mode {
                                            MosaicBrushMode::Stroke => MosaicBrushMode::RectBox,
                                            MosaicBrushMode::RectBox => MosaicBrushMode::Stroke,
                                        };
                                    }
                                    SubbarHit::SelectSticker(p) => st.sticker_preset = p,
                                }
                                st.trigger_repaint(hwnd);
                            }
                            return LRESULT(0);
                        }
                    }

                    // 标注绘制工具激活且点击在选区内
                    let cur_f = (st.cursor.0 as f32, st.cursor.1 as f32);
                    if st.active_tool != ToolKind::Select && sel.contains(st.cursor) {
                        st.commit_active_text_draft();
                        match st.active_tool {
                            ToolKind::Text => {
                                st.text_draft = Some(InlineTextDraft {
                                    pos: cur_f,
                                    text: String::new(),
                                    high_surrogate: None,
                                });
                                st.update_ime_position(hwnd, cur_f);
                                st.trigger_repaint(hwnd);
                            }
                            ToolKind::Sticker => {
                                let stamp = match st.sticker_preset {
                                    StickerPreset::StepNumber => {
                                        StickerStamp::Step(st.history.next_step_number())
                                    }
                                    StickerPreset::Check => StickerStamp::Check,
                                    StickerPreset::Cross => StickerStamp::Cross,
                                    StickerPreset::Warn => StickerStamp::Warn,
                                    StickerPreset::Paw => StickerStamp::Paw,
                                    StickerPreset::Smile => StickerStamp::Smile,
                                };
                                st.history.push(AnnotationItem {
                                    id: 0,
                                    color: PALETTE_COLORS[st.color_idx],
                                    size: st.stroke_size,
                                    shape: AnnotationShape::Sticker {
                                        center: cur_f,
                                        stamp,
                                    },
                                });
                                st.cached_crop_dirty = true;
                                st.trigger_repaint(hwnd);
                            }
                            ToolKind::Brush => {
                                st.draft_item = Some(AnnotationItem {
                                    id: u64::MAX,
                                    color: PALETTE_COLORS[st.color_idx],
                                    size: st.stroke_size,
                                    shape: AnnotationShape::Brush {
                                        points: vec![cur_f],
                                        highlighter: st.brush_highlighter,
                                    },
                                });
                                st.drag = DragState::DrawingAnnotation { start: cur_f };
                                let _ = SetCapture(hwnd);
                                st.cached_crop_dirty = true;
                                st.trigger_repaint(hwnd);
                            }
                            ToolKind::Mosaic if st.mosaic_mode == MosaicBrushMode::Stroke => {
                                st.draft_item = Some(AnnotationItem {
                                    id: u64::MAX,
                                    color: PALETTE_COLORS[st.color_idx],
                                    size: st.stroke_size,
                                    shape: AnnotationShape::MosaicStroke {
                                        points: vec![cur_f],
                                        effect: st.mosaic_effect,
                                    },
                                });
                                st.drag = DragState::DrawingAnnotation { start: cur_f };
                                let _ = SetCapture(hwnd);
                                st.cached_crop_dirty = true;
                                st.trigger_repaint(hwnd);
                            }
                            _ => {
                                st.drag = DragState::DrawingAnnotation { start: cur_f };
                                let _ = SetCapture(hwnd);
                            }
                        }
                        return LRESULT(0);
                    }

                    // 指针模式（Select）：优先点选已有标注进行二次拖拽编辑，否则命中 8 控制点或平移选区
                    st.commit_active_text_draft();
                    if sel.contains(st.cursor) && st.history.select_at(cur_f, s).is_some() {
                        st.history.begin_drag_selected();
                        st.drag = DragState::MovingAnnotation { last_cursor: cur_f };
                        let _ = SetCapture(hwnd);
                        st.cached_crop_dirty = true;
                        st.trigger_repaint(hwnd);
                        return LRESULT(0);
                    } else if st.history.selected_id.take().is_some() {
                        st.cached_crop_dirty = true;
                    }

                    match hit_test_selection(sel, st.cursor, (7.0 * s) as i32) {
                        SelectionHit::Handle(h) => {
                            st.drag = DragState::ResizingSelection {
                                handle: h,
                                start_cursor: st.cursor,
                                initial: sel,
                            };
                            let _ = SetCapture(hwnd);
                        }
                        SelectionHit::Inside if st.history.is_empty() => {
                            st.drag = DragState::MovingSelection {
                                start_cursor: st.cursor,
                                initial: sel,
                            };
                            let _ = SetCapture(hwnd);
                        }
                        SelectionHit::Outside if st.history.is_empty() => {
                            st.selection = None;
                            st.toolbar_manual_pos = None;
                            st.invalidate_async_tasks();
                            st.drag = DragState::CreatingSelection {
                                anchor: st.cursor,
                                moved: false,
                            };
                            let _ = SetCapture(hwnd);
                            st.trigger_repaint(hwnd);
                        }
                        _ => {
                            st.trigger_repaint(hwnd);
                        }
                    }
                    return LRESULT(0);
                }

                // 尚未创建选区：按下开始拉框（若未移动直接松开则自动锁定当前悬停吸附窗口！）
                st.drag = DragState::CreatingSelection {
                    anchor: st.cursor,
                    moved: false,
                };
                let _ = SetCapture(hwnd);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let prev_drag = std::mem::replace(&mut st.drag, DragState::None);
                let _ = ReleaseCapture();

                match prev_drag {
                    DragState::CreatingSelection { moved, .. } => {
                        if !moved {
                            if let Some(snap) = st.snapped_window {
                                st.selection = Some(snap);
                            }
                        } else if let Some(sel) = st.selection {
                            if sel.width() < 6 || sel.height() < 6 {
                                st.selection = st.snapped_window;
                            }
                        }
                        const MK_SHIFT_FLAG: usize = 0x0004;
                        let shift_held =
                            (wp.0 & MK_SHIFT_FLAG) != 0 || GetKeyState(VK_SHIFT.0 as i32) < 0;
                        if should_auto_confirm_selection(
                            st.params.mode,
                            st.params.config.quick_copy_mode,
                            shift_held,
                        ) {
                            if let Some(sel) = st.selection {
                                if sel.width() >= 4 && sel.height() >= 4 {
                                    st.handle_toolbar_action(hwnd, ToolbarAction::Confirm);
                                    return LRESULT(0);
                                }
                            }
                        }
                        st.trigger_repaint(hwnd);
                    }
                    DragState::DrawingAnnotation { .. } => {
                        if let Some(mut item) = st.draft_item.take() {
                            item.id = 0;
                            st.history.push(item);
                            st.cached_crop_dirty = true;
                        }
                        st.trigger_repaint(hwnd);
                    }
                    _ => {
                        st.trigger_repaint(hwnd);
                    }
                }
                st.sync_cursor_live();
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                if let Some(sel) = st.selection {
                    if sel.contains(st.cursor)
                        && !st.point_in_overlay_ui(st.cursor)
                        && st.text_draft.is_none()
                    {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Confirm);
                    }
                }
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                if st.long_session.is_some() {
                    st.exit_long_capture_to_normal(hwnd);
                    st.sync_cursor_live();
                } else if st.text_draft.is_some() {
                    st.commit_active_text_draft();
                    st.trigger_repaint(hwnd);
                    st.sync_cursor_live();
                } else if st.active_tool != ToolKind::Select {
                    st.active_tool = ToolKind::Select;
                    st.trigger_repaint(hwnd);
                    st.sync_cursor_live();
                } else if st.selection.is_some() {
                    // 右键退回重新框选态
                    st.selection = None;
                    st.history.clear();
                    st.toolbar_manual_pos = None;
                    st.invalidate_async_tasks();
                    st.trigger_repaint(hwnd);
                    st.sync_cursor_live();
                } else {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_CHAR => {
                if let Some(td) = &mut st.text_draft {
                    let u = wp.0 as u16;
                    if (0xD800..=0xDBFF).contains(&u) {
                        td.high_surrogate = Some(u);
                    } else if (0xDC00..=0xDFFF).contains(&u) {
                        if let Some(hi) = td.high_surrogate.take() {
                            if let Some(Ok(ch)) = char::decode_utf16([hi, u]).next() {
                                td.text.push(ch);
                            }
                        }
                    } else {
                        td.high_surrogate = None;
                        if u == 0x08 {
                            td.text.pop();
                        } else if u >= 0x20 {
                            if let Some(ch) = char::from_u32(u32::from(u)) {
                                td.text.push(ch);
                            }
                        }
                    }
                    let pos = td.pos;
                    st.update_ime_position(hwnd, pos);
                    st.trigger_repaint(hwnd);
                    return LRESULT(0);
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let vk = wp.0 as u16;
                let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;

                // 内联文字输入态按键处理
                if st.text_draft.is_some() {
                    if vk == VK_ESCAPE.0 {
                        st.text_draft = None;
                        st.trigger_repaint(hwnd);
                    } else if vk == VK_RETURN.0 {
                        if shift {
                            if let Some(td) = &mut st.text_draft {
                                td.text.push('\n');
                            }
                        } else {
                            st.commit_active_text_draft();
                        }
                        st.trigger_repaint(hwnd);
                    } else if vk == VK_BACK.0 {
                        // 由 WM_CHAR 0x08 统一处理退格
                    }
                    return LRESULT(0);
                }

                if vk == VK_SHIFT.0 {
                    st.show_rgb_decimal = !st.show_rgb_decimal;
                    st.trigger_repaint(hwnd);
                    return LRESULT(0);
                }

                if vk == VK_ESCAPE.0 {
                    if st.long_session.is_some() {
                        st.exit_long_capture_to_normal(hwnd);
                    } else if st.ocr_modal_open {
                        st.ocr_modal_open = false;
                        st.trigger_repaint(hwnd);
                    } else {
                        let _ = DestroyWindow(hwnd);
                    }
                    return LRESULT(0);
                }

                if vk == VK_RETURN.0 && st.selection.is_some() {
                    st.handle_toolbar_action(hwnd, ToolbarAction::Confirm);
                    return LRESULT(0);
                }

                if vk == VK_DELETE.0 || vk == VK_BACK.0 {
                    if st.history.delete_selected() {
                        st.cached_crop_dirty = true;
                        st.trigger_repaint(hwnd);
                    }
                    return LRESULT(0);
                }

                // Ctrl+Z 撤销 / Ctrl+Y 或 Ctrl+Shift+Z 重做 / Ctrl+S 保存 / Ctrl+C 完成复制
                if ctrl {
                    match vk as u8 {
                        b'Z' if shift => st.handle_toolbar_action(hwnd, ToolbarAction::Redo),
                        b'Z' => st.handle_toolbar_action(hwnd, ToolbarAction::Undo),
                        b'Y' => st.handle_toolbar_action(hwnd, ToolbarAction::Redo),
                        b'S' => st.handle_toolbar_action(hwnd, ToolbarAction::Save),
                        b'C' if st.selection.is_some() => {
                            st.handle_toolbar_action(hwnd, ToolbarAction::Confirm)
                        }
                        _ => {}
                    }
                    return LRESULT(0);
                }

                // 单键快捷切换：C 复制取色，R/O/N/A/B/M/T/V 切换工具，P 贴图
                match vk as u8 {
                    b'C' => {
                        st.pick_current_pixel_color_and_close(hwnd);
                        return LRESULT(0);
                    }
                    b'V' if st.selection.is_some() => {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Tool(ToolKind::Select));
                        return LRESULT(0);
                    }
                    b'R' if st.selection.is_some() => {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Tool(ToolKind::Rect));
                        return LRESULT(0);
                    }
                    b'O' if st.selection.is_some() => {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Tool(ToolKind::Ellipse));
                        return LRESULT(0);
                    }
                    b'N' if st.selection.is_some() => {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Tool(ToolKind::Sticker));
                        return LRESULT(0);
                    }
                    b'A' if st.selection.is_some() => {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Tool(ToolKind::Arrow));
                        return LRESULT(0);
                    }
                    b'B' if st.selection.is_some() => {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Tool(ToolKind::Brush));
                        return LRESULT(0);
                    }
                    b'M' if st.selection.is_some() => {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Tool(ToolKind::Mosaic));
                        return LRESULT(0);
                    }
                    b'T' if st.selection.is_some() => {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Tool(ToolKind::Text));
                        return LRESULT(0);
                    }
                    b'P' if st.selection.is_some() => {
                        st.handle_toolbar_action(hwnd, ToolbarAction::Pin);
                        return LRESULT(0);
                    }
                    _ => {}
                }

                // 方向键 1px（按住 Shift 为 10px）微调选区或已选中标注
                let step = if shift { 10 } else { 1 };
                let delta = if vk == VK_LEFT.0 {
                    Some((-step, 0))
                } else if vk == VK_RIGHT.0 {
                    Some((step, 0))
                } else if vk == VK_UP.0 {
                    Some((0, -step))
                } else if vk == VK_DOWN.0 {
                    Some((0, step))
                } else {
                    None
                };
                if let Some((dx, dy)) = delta {
                    if st.history.selected_id.is_some() {
                        st.history.begin_drag_selected();
                        st.history.drag_selected_by(dx as f32, dy as f32);
                        st.cached_crop_dirty = true;
                        st.trigger_repaint(hwnd);
                    } else if let Some(sel) = st.selection {
                        st.selection =
                            Some(sel.translate(dx, dy).clamp_within(st.params.frame.bounds));
                        st.trigger_repaint(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_TIMER => {
                if wp.0 == TIMER_LONG_SAMPLE {
                    if let Some(sel) = st.selection {
                        if let Some(live_crop) = capture_virtual_subrect_live(sel) {
                            let changed = st.long_session.as_mut().is_some_and(|lc| {
                                matches!(
                                    lc.feed_frame(live_crop),
                                    StitchOutcome::Appended { .. }
                                        | StitchOutcome::DirectionConflict
                                        | StitchOutcome::LostOverlap
                                        | StitchOutcome::ReachedMaxLimit
                                )
                            });
                            if changed {
                                st.trigger_repaint(hwnd);
                            }
                        }
                    }
                } else if wp.0 == TIMER_LONG_AUTOSCROLL {
                    if let (Some(sel), Some(lc)) = (st.selection, &st.long_session) {
                        if lc.auto_scrolling {
                            let center = ((sel.left + sel.right) / 2, (sel.top + sel.bottom) / 2);
                            inject_auto_scroll_wheel(center, lc.axis());
                        }
                    }
                }
                LRESULT(0)
            }
            WM_OVERLAY_ASYNC_DONE => {
                let payloads: Vec<AsyncResultPayload> = st
                    .async_inbox
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .drain(..)
                    .collect();
                for p in payloads {
                    match p {
                        AsyncResultPayload::Ocr { gen, res } if gen == st.async_gen => {
                            st.ocr_loading = false;
                            match res {
                                Ok(data) => {
                                    st.ocr_result = Some(data);
                                }
                                Err(err) => {
                                    st.ocr_result = Some(OcrResultData {
                                        full_text: err,
                                        lines: Vec::new(),
                                        paragraphs: Vec::new(),
                                    });
                                }
                            }
                        }
                        AsyncResultPayload::Translate { gen, res } if gen == st.async_gen => {
                            st.translate_loading = false;
                            match res {
                                Ok(out) => {
                                    st.ocr_result = Some(out.ocr.clone());
                                    st.translate_result = Some(out);
                                    st.translate_showing = true;
                                    st.cached_crop_dirty = true;
                                }
                                Err(err) => {
                                    let _ = st.params.event_tx.send(ScreenshotEvent::Notice {
                                        title: "屏幕翻译提示".into(),
                                        body: err,
                                    });
                                    (st.params.wake_ui)();
                                }
                            }
                        }
                        _ => {}
                    }
                }
                st.trigger_repaint(hwnd);
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = KillTimer(hwnd, TIMER_LONG_SAMPLE);
                let _ = KillTimer(hwnd, TIMER_LONG_AUTOSCROLL);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
