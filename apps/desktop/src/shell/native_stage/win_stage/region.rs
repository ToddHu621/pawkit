//! 根据渲染轮廓同步原生窗口区域，使空白区域可以跨进程点击穿透。

use super::super::hit_test::{hit_state, top_paw_hit_state, HitSnapshot};
use super::{MAIN_STAGE_HWND, REGION_GENERATION, TOP_PAW_HWND};
use std::sync::atomic::Ordering as AtomicOrdering;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CAPTION_BUTTON_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, ExtCreateRegion, SetWindowRgn, HRGN, RDH_RECTANGLES,
    RGNDATAHEADER, RGN_OR,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible,
};

#[derive(Default)]
pub(super) struct CaptionButtons {
    frame: Option<(HWND, i32, i32, Instant)>,
    relative: Option<RECT>,
    yielding: bool,
}

fn should_yield_to_caption(
    cursor_in_stage: Option<(i32, i32)>,
    cut: (i32, i32, i32, i32),
    over_ui: bool,
    was_yielding: bool,
    busy: bool,
) -> bool {
    if busy || over_ui {
        return false;
    }
    let Some((cx, cy)) = cursor_in_stage else {
        return false;
    };
    let pad = if was_yielding { 6 } else { 0 };
    cx >= cut.0 - pad && cx < cut.2 + pad && cy >= cut.1 - pad && cy < cut.3 + pad
}

struct CaptionOverlap {
    cut: (i32, i32, i32, i32),
    pet_origin: (i32, i32),
}

impl CaptionButtons {
    pub(super) unsafe fn resolve(
        &mut self,
        stage: HWND,
        snap: &HitSnapshot,
        busy: bool,
    ) -> (Option<(i32, i32, i32, i32)>, bool) {
        let Some(CaptionOverlap { cut, pet_origin }) = self.overlap_with_origin(stage, snap) else {
            self.yielding = false;
            return (None, false);
        };
        let mut cursor = POINT::default();
        let cursor_in_stage = GetCursorPos(&mut cursor)
            .ok()
            .map(|_| (cursor.x - pet_origin.0, cursor.y - pet_origin.1));
        let over_ui = cursor_in_stage.is_some_and(|(cx, cy)| snap.contains_ui_px(cx, cy));
        let yield_now =
            should_yield_to_caption(cursor_in_stage, cut, over_ui, self.yielding, busy);
        self.yielding = yield_now;
        if yield_now {
            (Some(cut), true)
        } else {
            (None, false)
        }
    }

    unsafe fn overlap_with_origin(
        &mut self,
        stage: HWND,
        snap: &HitSnapshot,
    ) -> Option<CaptionOverlap> {
        let cat = snap.cat_rect_px;
        if snap.hidden || ((cat.0 >= cat.2 || cat.1 >= cat.3) && snap.props.is_empty()) {
            return None;
        }
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == stage {
            return None;
        }
        let mut window = RECT::default();
        let mut pet = RECT::default();
        GetWindowRect(fg, &mut window).ok()?;
        GetWindowRect(stage, &mut pet).ok()?;
        if pet.right <= window.left
            || window.right <= pet.left
            || pet.bottom <= window.top
            || window.bottom <= pet.top
        {
            return None;
        }
        let width = window.right - window.left;
        let height = window.bottom - window.top;
        // DWM reports coordinates relative to the whole window. Reuse the metrics
        // between frames, but follow a moving window with its current screen origin.
        if !self.frame.is_some_and(|(hwnd, w, h, at)| {
            hwnd == fg && w == width && h == height && at.elapsed() < Duration::from_secs(1)
        }) {
            self.frame = Some((fg, width, height, Instant::now()));
            self.relative = None;
            let mut pid = 0;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid == 0
                || pid == GetCurrentProcessId()
                || IsIconic(fg).as_bool()
                || !IsWindowVisible(fg).as_bool()
            {
                return None;
            }
            let mut buttons = RECT::default();
            DwmGetWindowAttribute(
                fg,
                DWMWA_CAPTION_BUTTON_BOUNDS,
                (&mut buttons as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            )
            .ok()?;
            if buttons.left < 0
                || buttons.top < 0
                || buttons.right > width
                || buttons.bottom > height
                || buttons.left >= buttons.right
                || buttons.top >= buttons.bottom
            {
                return None;
            }
            self.relative = Some(buttons);
        }
        let buttons = self.relative?;
        let dx = window.left - pet.left;
        let dy = window.top - pet.top;
        let cut = (
            dx + buttons.left,
            dy + buttons.top,
            dx + buttons.right,
            dy + buttons.bottom,
        );
        let overlaps =
            |(l, t, r, b)| l < r && t < b && l < cut.2 && cut.0 < r && t < cut.3 && cut.1 < b;
        (overlaps(cat) || snap.props.iter().any(|p| overlaps(p.rect_px))).then_some(
            CaptionOverlap {
                cut,
                pet_origin: (pet.left, pet.top),
            },
        )
    }
}

#[derive(Default)]
pub(super) struct StageRegion {
    applied: Option<(i32, i32, u64, u64)>,
    applied_envelope: Option<(i32, i32, i32, i32)>,
    envelope_ctx: Option<(i32, i32, u64)>,
}

fn morph_ui_bounds_iter(
    rects: impl IntoIterator<Item = (i32, i32, i32, i32)>,
    w: i32,
    h: i32,
) -> Option<(i32, i32, i32, i32)> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut min_l = i32::MAX;
    let mut min_t = i32::MAX;
    let mut max_r = i32::MIN;
    let mut max_b = i32::MIN;
    for (l, t, r, b) in rects {
        if r > l && b > t {
            min_l = min_l.min(l);
            min_t = min_t.min(t);
            max_r = max_r.max(r);
            max_b = max_b.max(b);
        }
    }
    if min_l >= max_r || min_t >= max_b {
        return None;
    }
    let padded = (
        (min_l - 4).clamp(0, w),
        (min_t - 4).clamp(0, h),
        (max_r + 4).clamp(0, w),
        (max_b + 4).clamp(0, h),
    );
    (padded.2 > padded.0 && padded.3 > padded.1).then_some(padded)
}

#[cfg(test)]
fn morph_ui_bounds(rects: &[(i32, i32, i32, i32)], w: i32, h: i32) -> Option<(i32, i32, i32, i32)> {
    morph_ui_bounds_iter(rects.iter().copied(), w, h)
}

fn expand_morph_envelope(
    prev: Option<(i32, i32, i32, i32)>,
    need: (i32, i32, i32, i32),
    w: i32,
    h: i32,
) -> Option<(i32, i32, i32, i32)> {
    if let Some(env) = prev {
        if env.0 <= need.0 && env.1 <= need.1 && env.2 >= need.2 && env.3 >= need.3 {
            return None;
        }
    }
    const MORPH_ENVELOPE_MARGIN_PX: i32 = 24;
    let expanded = (
        (need.0 - MORPH_ENVELOPE_MARGIN_PX).clamp(0, w),
        (need.1 - MORPH_ENVELOPE_MARGIN_PX).clamp(0, h),
        (need.2 + MORPH_ENVELOPE_MARGIN_PX).clamp(0, w),
        (need.3 + MORPH_ENVELOPE_MARGIN_PX).clamp(0, h),
    );
    let next = match prev {
        Some(p) => (
            p.0.min(expanded.0),
            p.1.min(expanded.1),
            p.2.max(expanded.2),
            p.3.max(expanded.3),
        ),
        None => expanded,
    };
    Some(next)
}

impl StageRegion {
    pub(super) unsafe fn sync(&mut self, hwnd: HWND, snap: &HitSnapshot) {
        let Some((w, h)) = window_extent(hwnd) else {
            return;
        };
        let gen = REGION_GENERATION.load(AtomicOrdering::Relaxed);
        let has_cat = snap.cat_rect_px.2 > snap.cat_rect_px.0
            && snap.cat_rect_px.3 > snap.cat_rect_px.1
            && snap.cat_mask.bits.iter().any(|&b| b != 0);

        if snap.morphing
            && !snap.hidden
            && (!snap.ui_rects_px.is_empty() || !snap.visual_extra_rects_px.is_empty())
            && !has_cat
            && snap.props.is_empty()
        {
            let combined = snap
                .ui_rects_px
                .iter()
                .chain(snap.visual_extra_rects_px.iter())
                .copied();
            if let Some(need) = morph_ui_bounds_iter(combined, w, h) {
                let prev = if self.envelope_ctx == Some((w, h, gen)) {
                    self.applied_envelope
                } else {
                    None
                };
                let Some(next_env) = expand_morph_envelope(prev, need, w, h) else {
                    // Existing envelope already covers the morphing rect; WM_NCHITTEST provides
                    // exact per-pixel hit testing so we skip SetWindowRgn completely this frame.
                    return;
                };
                let rgn = CreateRectRgn(next_env.0, next_env.1, next_env.2, next_env.3);
                if !rgn.0.is_null() && set_stage_region(hwnd, Some(rgn)) {
                    self.applied_envelope = Some(next_env);
                    self.envelope_ctx = Some((w, h, gen));
                    self.applied = None;
                    return;
                }
            }
        }

        // Settled or non-morphing: clear any morph envelope and tighten to exact outline.
        self.applied_envelope = None;
        self.envelope_ctx = None;

        let sig = (w, h, snap.outline_signature(), gen);
        if self.applied == Some(sig) {
            return;
        }
        // A full rectangular fallback can intercept input from other processes.
        if set_stage_region(hwnd, build_outline_hrgn(snap, w, h)) {
            self.applied = Some(sig);
        } else {
            self.applied = None;
            let _ = set_stage_region(hwnd, empty_region());
        }
    }
}

unsafe fn window_extent(hwnd: HWND) -> Option<(i32, i32)> {
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect).ok()?;
    Some((rect.right - rect.left, rect.bottom - rect.top))
}

pub(super) unsafe fn set_stage_region(hwnd: HWND, region: Option<HRGN>) -> bool {
    let Some(region) = region else {
        return false;
    };
    // Never pass bRedraw=true on transparent DWM-composited windows: synchronous GDI redraws
    // stall the UI thread and cause frame drops during high-refresh capsule morphing.
    if SetWindowRgn(hwnd, region, false) != 0 {
        return true; // Windows owns the region after a successful call.
    }
    let _ = DeleteObject(region);
    false
}

pub(super) unsafe fn empty_region() -> Option<HRGN> {
    let region = CreateRectRgn(0, 0, 0, 0);
    (!region.0.is_null()).then_some(region)
}

pub(in crate::shell::native_stage) fn refresh_regions_for_ole_drag() {
    REGION_GENERATION.fetch_add(1, AtomicOrdering::Relaxed);
    for (raw, state) in [
        (&MAIN_STAGE_HWND, hit_state()),
        (&TOP_PAW_HWND, top_paw_hit_state()),
    ] {
        let hwnd = HWND(raw.load(AtomicOrdering::Relaxed) as *mut _);
        let snap = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        unsafe {
            if let Some((w, h)) = window_extent(hwnd) {
                if !set_stage_region(hwnd, build_outline_hrgn(&snap, w, h)) {
                    let _ = set_stage_region(hwnd, empty_region());
                }
            }
        }
    }
}

fn mask_rects(rect: (i32, i32, i32, i32), rows: &[u128; 128], w: i32, h: i32) -> Vec<RECT> {
    let (l, t, r, b) = rect;
    if r <= l || b <= t {
        return Vec::new();
    }
    let mut rects = Vec::new();
    for (row, &bits) in rows.iter().enumerate() {
        let y0 = (t + row as i32 * (b - t) / 128).clamp(0, h);
        let y1 = (t + (row as i32 + 1) * (b - t) / 128).clamp(0, h);
        if y1 <= y0 {
            continue;
        }
        // Neighboring bands share the same pixel boundary at fractional DPI.
        let mut remaining = bits;
        while remaining != 0 {
            let first = remaining.trailing_zeros();
            let count = (remaining >> first).trailing_ones();
            let end = first + count;
            let x0 = (l + first as i32 * (r - l) / 128).clamp(0, w);
            let x1 = (l + end as i32 * (r - l) / 128).clamp(0, w);
            if x1 > x0 {
                rects.push(RECT {
                    left: x0,
                    top: y0,
                    right: x1,
                    bottom: y1,
                });
            }
            if end == 128 {
                break;
            }
            remaining &= u128::MAX << end;
        }
    }
    rects
}

unsafe fn region_from_bands(rects: &[RECT]) -> Option<HRGN> {
    if rects.is_empty() {
        return empty_region();
    }
    // RGNDATA stores a header followed by aligned, non-overlapping RECTs.
    const HEADER_RECTS: usize = 2;
    const _: () =
        assert!(std::mem::size_of::<RGNDATAHEADER>() == HEADER_RECTS * std::mem::size_of::<RECT>());
    let mut data = vec![RECT::default(); HEADER_RECTS];
    let mut bounds = rects[0];
    for rect in &rects[1..] {
        bounds.left = bounds.left.min(rect.left);
        bounds.top = bounds.top.min(rect.top);
        bounds.right = bounds.right.max(rect.right);
        bounds.bottom = bounds.bottom.max(rect.bottom);
    }
    let header = RGNDATAHEADER {
        dwSize: std::mem::size_of::<RGNDATAHEADER>() as u32,
        iType: RDH_RECTANGLES,
        nCount: rects.len() as u32,
        nRgnSize: std::mem::size_of_val(rects) as u32,
        rcBound: bounds,
    };
    data.as_mut_ptr().cast::<RGNDATAHEADER>().write(header);
    data.extend_from_slice(rects);
    let region = ExtCreateRegion(
        None,
        std::mem::size_of_val(data.as_slice()) as u32,
        data.as_ptr().cast(),
    );
    (!region.0.is_null()).then_some(region)
}

unsafe fn build_outline_hrgn(snap: &HitSnapshot, w: i32, h: i32) -> Option<HRGN> {
    if snap.hidden || w <= 0 || h <= 0 {
        return empty_region();
    }
    // When the pointer hovers an overlapping foreground window's `— □ ×` caption buttons,
    // step the entire pet & desk aside cleanly instead of slicing a rectangular hole through
    // the cat's face/keyboard. Explicitly opened Pawkit menus (`ui_rects_px`) stay usable.
    let base = if snap.caption_yield {
        empty_region()?
    } else {
        let cat_row = |y: usize| -> u128 {
            let bits = &snap.cat_mask.bits;
            u128::from(bits[y * 2]) | (u128::from(bits[y * 2 + 1]) << 64)
        };
        // A single mask cell around the sprite keeps the antialiased fur edge.
        let cat = std::array::from_fn(|y: usize| {
            let bits = cat_row(y.saturating_sub(1)) | cat_row(y) | cat_row((y + 1).min(127));
            bits | (bits << 1) | (bits >> 1)
        });
        region_from_bands(&mask_rects(snap.cat_rect_px, &cat, w, h))?
    };
    let union = |part: HRGN| {
        let _ = CombineRgn(base, base, part, RGN_OR);
        let _ = DeleteObject(part);
    };
    let union_rect = |(l, t, r, b): (i32, i32, i32, i32)| {
        let (l, t, r, b) = (l.clamp(0, w), t.clamp(0, h), r.clamp(0, w), b.clamp(0, h));
        if r > l && b > t {
            let part = CreateRectRgn(l, t, r, b);
            if !part.0.is_null() {
                union(part);
            }
        }
    };
    let has_cat = !snap.caption_yield
        && snap.cat_rect_px.2 > snap.cat_rect_px.0
        && snap.cat_rect_px.3 > snap.cat_rect_px.1
        && snap.cat_mask.bits.iter().any(|&b| b != 0);
    // TopPaw-only visual HRGN: pad by +10 physical px so soft outer drop shadows render unclipped
    // while WM_NCHITTEST keeps exact unpadded click-through bounds from HitSnapshot.
    let ui_shadow_pad = if !has_cat
        && !snap.caption_yield
        && snap.props.is_empty()
        && (!snap.ui_rects_px.is_empty() || !snap.visual_extra_rects_px.is_empty())
    {
        10
    } else {
        0
    };
    if !snap.caption_yield {
        for hit in &snap.props {
            if let Some(prop) = &hit.prop {
                let (l, t, r, b) = hit.rect_px;
                if r <= 0 || b <= 0 || l >= w || t >= h {
                    continue;
                }
                let mask = prop.region_mask_rows();
                if let Some(part) = region_from_bands(&mask_rects(hit.rect_px, &mask, w, h)) {
                    union(part);
                }
            } else {
                union_rect(hit.rect_px);
            }
        }
        for &(l, t, r, b) in &snap.visual_extra_rects_px {
            if r > l && b > t {
                union_rect((
                    l - ui_shadow_pad,
                    t - ui_shadow_pad,
                    r + ui_shadow_pad,
                    b + ui_shadow_pad,
                ));
            }
        }
    }
    for &(l, t, r, b) in &snap.ui_rects_px {
        if r > l && b > t {
            union_rect((
                l - ui_shadow_pad,
                t - ui_shadow_pad,
                r + ui_shadow_pad,
                b + ui_shadow_pad,
            ));
        }
    }
    Some(base)
}

#[cfg(test)]
#[test]
fn native_stage_region_excludes_canvas_gaps_and_transparent_prop_pixels() {
    use crate::pet::jb6_book::CroppedProp;
    use crate::shell::native_stage::PropHitBox;
    use std::sync::Arc;
    use windows::Win32::Graphics::Gdi::PtInRegion;

    let mut snap = HitSnapshot {
        cat_rect_px: (-10, 38, 118, 166),
        ui_rects_px: vec![(180, 8, 240, 32)],
        ..Default::default()
    };
    // Two patches in the cat mask leave a hole between the paws.
    snap.cat_mask.bits[40 * 2] = (1 << 20) | (1 << 35);
    let mut rgba = vec![0; 8 * 8 * 4];
    for y in 2..6 {
        for x in 2..6 {
            rgba[(y * 8 + x) * 4 + 3] = 255;
        }
    }
    snap.props.push(PropHitBox {
        rect_px: (96, 84, 136, 124),
        prop: Some(Arc::new(CroppedProp {
            width: 8,
            height: 8,
            rgba_premul: rgba,
        })),
    });

    unsafe {
        let region = build_outline_hrgn(&snap, 200, 155).unwrap();
        for point in [(10, 78), (25, 78), (117, 104), (195, 18)] {
            assert!(PtInRegion(region, point.0, point.1).as_bool(), "{point:?}");
        }
        for point in [(17, 78), (98, 86), (158, 90), (204, 18), (185, 36)] {
            assert!(!PtInRegion(region, point.0, point.1).as_bool(), "{point:?}");
        }
        let _ = DeleteObject(region);

        snap.hidden = true;
        let region = build_outline_hrgn(&snap, 200, 155).unwrap();
        assert!(!PtInRegion(region, 195, 18).as_bool());
        assert!(!PtInRegion(region, 10, 78).as_bool());
        let _ = DeleteObject(region);
    }
}

#[cfg(test)]
#[test]
fn morph_envelope_skips_contained_frames_and_expands_smoothly() {
    let need1 = morph_ui_bounds(&[(100, 10, 300, 50)], 500, 400).unwrap();
    assert_eq!(need1, (96, 6, 304, 54));

    let env1 = expand_morph_envelope(None, need1, 500, 400).unwrap();
    assert_eq!(env1, (72, 0, 328, 78));

    // Slightly growing within margin -> skip SetWindowRgn completely (None).
    let need2 = morph_ui_bounds(&[(90, 10, 310, 60)], 500, 400).unwrap();
    assert_eq!(expand_morph_envelope(Some(env1), need2, 500, 400), None);

    // Collapsing / shrinking -> always contained, skip SetWindowRgn completely (None).
    let need_shrink = morph_ui_bounds(&[(140, 12, 260, 44)], 500, 400).unwrap();
    assert_eq!(
        expand_morph_envelope(Some(env1), need_shrink, 500, 400),
        None
    );

    // Expanding past margin -> union with previous envelope + 24px margin, clamped to window.
    let need3 = morph_ui_bounds(&[(60, 10, 360, 180)], 500, 400).unwrap();
    let env2 = expand_morph_envelope(Some(env1), need3, 500, 400).unwrap();
    assert_eq!(env2, (32, 0, 388, 208));
}

#[cfg(test)]
#[test]
fn top_paw_outline_hrgn_pads_for_soft_shadow_without_affecting_hit_test() {
    use windows::Win32::Graphics::Gdi::PtInRegion;

    let snap = HitSnapshot {
        ui_rects_px: vec![(40, 6, 200, 40)],
        ..Default::default()
    };
    unsafe {
        let region = build_outline_hrgn(&snap, 240, 80).unwrap();
        // Inside +10px visual shadow halo (and clamped at top y=0)
        assert!(PtInRegion(region, 31, 20).as_bool());
        assert!(PtInRegion(region, 209, 20).as_bool());
        assert!(PtInRegion(region, 100, 49).as_bool());
        assert!(PtInRegion(region, 100, 0).as_bool());
        // Beyond +10px visual halo stays excluded
        assert!(!PtInRegion(region, 29, 20).as_bool());
        assert!(!PtInRegion(region, 211, 20).as_bool());
        assert!(!PtInRegion(region, 100, 51).as_bool());
        let _ = DeleteObject(region);
    }
    // Hit test remains exact and unpadded so outer shadow halo stays click-through.
    assert!(snap.contains_window_px(40, 20));
    assert!(!snap.contains_window_px(35, 20));
    assert!(!snap.contains_window_px(205, 20));
}

#[cfg(test)]
#[test]
fn visual_extra_rects_expand_hrgn_for_notch_ears_without_expanding_hit_test() {
    use windows::Win32::Graphics::Gdi::PtInRegion;

    let snap = HitSnapshot {
        ui_rects_px: vec![(60, 0, 220, 120)],
        visual_extra_rects_px: vec![(40, 0, 240, 26)],
        ..Default::default()
    };
    unsafe {
        let region = build_outline_hrgn(&snap, 280, 160).unwrap();
        // Top notch ear shoulder lies inside visual HRGN (plus 10px shadow pad).
        assert!(PtInRegion(region, 42, 6).as_bool());
        assert!(PtInRegion(region, 238, 6).as_bool());
        // Lower side beside body stays outside the ear band so empty desktop clicks pass through.
        assert!(!PtInRegion(region, 42, 80).as_bool());
        assert!(!PtInRegion(region, 238, 80).as_bool());
        let _ = DeleteObject(region);
    }
    // Morph bounds also cover visual_extra_rects_px.
    let bounds = morph_ui_bounds_iter(
        snap.ui_rects_px
            .iter()
            .chain(snap.visual_extra_rects_px.iter())
            .copied(),
        280,
        160,
    )
    .unwrap();
    assert_eq!(bounds, (36, 0, 244, 124));
    // WM_NCHITTEST excludes visual_extra_rects_px so empty ear corner stays click-through.
    assert!(snap.contains_window_px(100, 10));
    assert!(!snap.contains_window_px(45, 10));
    assert!(!snap.contains_window_px(235, 10));
}

#[cfg(test)]
#[test]
fn system_caption_buttons_yield_only_on_hover_without_slicing_the_pet_face() {
    use crate::shell::native_stage::PropHitBox;
    use windows::Win32::Graphics::Gdi::PtInRegion;

    let cut = (50, 20, 110, 45);
    // Pointer outside caption buttons -> do NOT yield (pet & keyboard stay 100% intact).
    assert!(!should_yield_to_caption(Some((20, 30)), cut, false, false, false));
    // Pointer enters caption buttons -> yield cleanly.
    assert!(should_yield_to_caption(Some((75, 30)), cut, false, false, false));
    // Hysteresis keeps yield active within 6px while sliding across `— □ ×`.
    assert!(should_yield_to_caption(Some((46, 30)), cut, false, true, false));
    assert!(!should_yield_to_caption(Some((40, 30)), cut, false, true, false));
    // Dragging/editing or hovering an open Pawkit UI card never yields.
    assert!(!should_yield_to_caption(Some((75, 30)), cut, true, false, false));
    assert!(!should_yield_to_caption(Some((75, 30)), cut, false, true, true));

    let mut snap = HitSnapshot {
        cat_rect_px: (0, 0, 80, 80),
        props: vec![PropHitBox {
            rect_px: (80, 10, 120, 60),
            prop: None,
        }],
        caption_buttons_px: None,
        caption_yield: false,
        ui_rects_px: vec![(70, 23, 77, 33)],
        visual_extra_rects_px: vec![(81, 15, 101, 35)],
        ..Default::default()
    };
    snap.cat_mask.bits.fill(u64::MAX);
    let normal_sig = snap.outline_signature();

    // When NOT yielding, the cat & props are never sliced by a caption-button hole.
    for point in [(49, 30), (63, 20), (90, 44), (74, 27)] {
        assert!(snap.contains_window_px(point.0, point.1), "{point:?}");
        unsafe {
            let rgn = build_outline_hrgn(&snap, 128, 90).unwrap();
            assert!(PtInRegion(rgn, point.0, point.1).as_bool(), "{point:?}");
            let _ = DeleteObject(rgn);
        }
    }

    // When hovering `— □ ×` (`caption_yield = true`), pet & props yield cleanly while
    // open Pawkit UI menus (`ui_rects_px`) remain visible and interactive.
    snap.caption_buttons_px = Some(cut);
    snap.caption_yield = true;
    assert_ne!(snap.outline_signature(), normal_sig);
    for (point, expected) in [
        ((49, 30), false),
        ((63, 20), false),
        ((90, 44), false),
        ((74, 27), true),
    ] {
        assert_eq!(snap.contains_window_px(point.0, point.1), expected, "{point:?}");
        unsafe {
            let rgn = build_outline_hrgn(&snap, 128, 90).unwrap();
            assert_eq!(PtInRegion(rgn, point.0, point.1).as_bool(), expected, "{point:?}");
            let _ = DeleteObject(rgn);
        }
    }
}
