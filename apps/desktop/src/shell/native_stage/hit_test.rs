//! 可交互画面与窗口命中快照。

use crate::pet::{jb6_book::CroppedProp, touch_deform::AlphaMask128};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone)]
pub struct PropHitBox {
    pub rect_px: (i32, i32, i32, i32),
    pub prop: Option<Arc<CroppedProp>>,
}

#[derive(Clone, Default)]
pub struct HitSnapshot {
    pub hidden: bool,
    pub morphing: bool,
    pub ui_rects_px: Vec<(i32, i32, i32, i32)>,
    /// 仅并入原生窗口可视裁剪区（HRGN）以防凹肩/外扩视觉元素被裁，严禁参与 `WM_NCHITTEST` 点击命中。
    pub visual_extra_rects_px: Vec<(i32, i32, i32, i32)>,
    pub cat_rect_px: (i32, i32, i32, i32),
    pub cat_mask: AlphaMask128,
    /// Foreground caption controls remain accessible through the pet and its props.
    pub caption_buttons_px: Option<(i32, i32, i32, i32)>,
    /// True only while the pointer is actively hovering overlapping foreground caption buttons
    /// (`— □ ×`), so the pet/desk temporarily steps aside cleanly instead of slicing the face.
    pub caption_yield: bool,
    pub props: Vec<PropHitBox>,
    pub glass_blur_pieces: Vec<crate::shell::backdrop::GlassBlurPiece>,
}

impl HitSnapshot {
    fn over_caption_buttons(&self, x: i32, y: i32) -> bool {
        self.caption_buttons_px
            .is_some_and(|(l, t, r, b)| x >= l && x < r && y >= t && y < b)
    }

    pub fn contains_window_px(&self, x: i32, y: i32) -> bool {
        self.contains_cat_px(x, y, 1) || self.contains_ui_or_prop_px(x, y)
    }

    pub fn contains_cat_px(&self, x: i32, y: i32, margin_cells: i32) -> bool {
        let (left, top, right, bottom) = self.cat_rect_px;
        if self.hidden
            || self.caption_yield
            || x < left
            || x >= right
            || y < top
            || y >= bottom
            || self.over_caption_buttons(x, y)
        {
            return false;
        }
        let u = (x - left) as f32 / (right - left) as f32;
        let v = (y - top) as f32 / (bottom - top) as f32;
        if margin_cells == 0 {
            self.cat_mask.contains_uv(u, v)
        } else {
            self.cat_mask.hit(u, v, margin_cells)
        }
    }

    /// 仅检测是否命中抽屉、气泡、猫爪面板等独立交互卡片（不含猫咪与桌面道具）。
    pub fn contains_ui_px(&self, x: i32, y: i32) -> bool {
        !self.hidden
            && self
                .ui_rects_px
                .iter()
                .any(|&(l, t, r, b)| x >= l && x < r && y >= t && y < b)
    }

    /// 仅检测是否命中抽屉、悬浮按钮条或可见道具像素（不含猫咪剪影本身），用于判断“点在弹窗/按钮之外”。
    pub fn contains_ui_or_prop_px(&self, x: i32, y: i32) -> bool {
        if self.hidden {
            return false;
        }
        if self.contains_ui_px(x, y) {
            return true;
        }
        if self.caption_yield || self.over_caption_buttons(x, y) {
            return false;
        }
        for p in &self.props {
            let (pl, pt, pr, pb) = p.rect_px;
            if pr > pl && pb > pt && x >= pl && x < pr && y >= pt && y < pb {
                if let Some(prop) = &p.prop {
                    let u = (x - pl) as f32 / (pr - pl) as f32;
                    let v = (y - pt) as f32 / (pb - pt) as f32;
                    if prop.hit(u, v) {
                        return true;
                    }
                } else {
                    return true;
                }
            }
        }
        false
    }
}

static HIT_STATE: OnceLock<Mutex<HitSnapshot>> = OnceLock::new();
static TOP_PAW_HIT_STATE: OnceLock<Mutex<HitSnapshot>> = OnceLock::new();

pub(super) fn hit_state() -> &'static Mutex<HitSnapshot> {
    HIT_STATE.get_or_init(|| Mutex::new(HitSnapshot::default()))
}

pub(crate) fn main_stage_contains_pointer_px(x: i32, y: i32) -> bool {
    HIT_STATE
        .get()
        .and_then(|state| state.try_lock().ok())
        .is_some_and(|snapshot| snapshot.contains_window_px(x, y))
}

pub(super) fn top_paw_hit_state() -> &'static Mutex<HitSnapshot> {
    TOP_PAW_HIT_STATE.get_or_init(|| Mutex::new(HitSnapshot::default()))
}

/// 在执行模态 OLE 文件拖出（`SHDoDragDrop`）前临时清空弹出抽屉命中矩形，
/// 让被抽屉遮住的微信/资源管理器窗口可直接作为拖放落点接收文件。
pub fn clear_ui_hit_rects_for_ole_drag() {
    if let Ok(mut guard) = hit_state().lock() {
        guard.ui_rects_px.clear();
        guard.visual_extra_rects_px.clear();
    }
    if let Ok(mut guard) = top_paw_hit_state().lock() {
        guard.ui_rects_px.clear();
        guard.visual_extra_rects_px.clear();
    }
    #[cfg(windows)]
    super::win_stage::refresh_regions_for_ole_drag();
}

impl HitSnapshot {
    pub fn outline_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hidden.hash(&mut h);
        self.cat_rect_px.hash(&mut h);
        self.caption_buttons_px.hash(&mut h);
        self.caption_yield.hash(&mut h);
        self.ui_rects_px.hash(&mut h);
        self.visual_extra_rects_px.hash(&mut h);
        self.cat_mask.bits.hash(&mut h);
        for p in &self.props {
            p.rect_px.hash(&mut h);
            p.prop.as_ref().map(Arc::as_ptr).hash(&mut h);
        }
        h.finish()
    }
}
