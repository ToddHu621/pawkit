//! 显示器工作区、缩放比例与布局更新缓存。

use std::sync::{
    atomic::{AtomicU64, Ordering as AtomicOrdering},
    Arc,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    MONITORINFOF_PRIMARY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_SETTINGCHANGE,
};

#[cfg(windows)]
use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
#[cfg(windows)]
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

/// 显示器工作区与 DPI 信息（按主屏优先、坐标排序，保证索引稳定）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorWorkArea {
    pub index: usize,
    pub work_area: (i32, i32, i32, i32),
    pub scale_factor_x100: u32,
    pub primary: bool,
}

impl MonitorWorkArea {
    /// A saved monitor hint must be inside the half-open Windows work rectangle,
    /// even when the pointer has slipped a few pixels across a shared edge.
    pub fn interior_point(self, cursor: (i32, i32)) -> (i32, i32) {
        let (left, top, right, bottom) = self.work_area;
        (cursor.0.clamp(left, right - 1), cursor.1.clamp(top, bottom - 1))
    }

    pub fn display_scale(self) -> f32 {
        self.scale_factor_x100 as f32 / 100.0
    }

    fn owns_shared_edge_release(self, neighbor: Self, cursor: (i32, i32)) -> bool {
        let (left, top, right, bottom) = self.work_area;
        let (other_left, other_top, other_right, other_bottom) = neighbor.work_area;
        let (x, y) = cursor;
        let slip = (16.0 * self.display_scale()).round() as i32;
        // Keep the side we approached until the pointer deliberately enters the next display.
        let shared_side = y >= top.max(other_top) && y < bottom.min(other_bottom)
            && ((right == other_left && x >= right && x - right <= slip)
                || (left == other_right && x < left && left - x <= slip));
        let shared_bottom = bottom == other_top && y >= bottom && y - bottom <= slip
            && x >= left.max(other_left) && x < right.min(other_right);
        shared_side || shared_bottom
    }
}

static MONITOR_LAYOUT_GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) struct MonitorWorkAreaCache {
    generation: u64,
    areas: Arc<[MonitorWorkArea]>,
}

impl MonitorWorkAreaCache {
    pub(crate) fn new() -> Self {
        Self {
            generation: MONITOR_LAYOUT_GENERATION.load(AtomicOrdering::Relaxed),
            areas: enumerate_monitor_work_areas().into(),
        }
    }

    pub(crate) fn refresh(&mut self) -> bool {
        self.refresh_for_generation(
            MONITOR_LAYOUT_GENERATION.load(AtomicOrdering::Relaxed),
            enumerate_monitor_work_areas,
        )
    }

    fn refresh_for_generation(
        &mut self,
        generation: u64,
        enumerate: impl FnOnce() -> Vec<MonitorWorkArea>,
    ) -> bool {
        if self.generation == generation {
            return false;
        }
        self.generation = generation;
        let areas = enumerate();
        if self.areas.as_ref() == areas.as_slice() {
            return false;
        }
        self.areas = areas.into();
        true
    }

    pub(crate) fn pet_drag_monitor(
        &self,
        cursor: (i32, i32),
        cursor_area: Option<(i32, i32, i32, i32)>,
        previous: Option<MonitorWorkArea>,
    ) -> MonitorWorkArea {
        // Windows also identifies the cursor's display when it is over a reserved taskbar strip.
        let current = self.areas.iter().copied().find(|m| Some(m.work_area) == cursor_area)
            .unwrap_or_else(|| crate::shell::paw_physics::monitor_for_screen_px(&self.areas, cursor.0, cursor.1));
        previous.filter(|m| self.areas.contains(m) && m.owns_shared_edge_release(current, cursor))
            .unwrap_or(current)
    }

    pub(crate) fn snapshot(&self) -> Arc<[MonitorWorkArea]> {
        self.areas.clone()
    }
}

#[cfg(windows)]
pub(super) fn note_monitor_layout_message(msg: u32) {
    // WM_SETTINGCHANGE also covers taskbar/work-area changes with identical resolution.
    if matches!(msg, WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE) {
        MONITOR_LAYOUT_GENERATION.fetch_add(1, AtomicOrdering::Relaxed);
    }
}

#[cfg(windows)]
pub fn enumerate_monitor_work_areas() -> Vec<MonitorWorkArea> {
    unsafe extern "system" fn enum_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lp: LPARAM,
    ) -> BOOL {
        let list = &mut *(lp.0 as *mut Vec<MonitorWorkArea>);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            let scale_x100 = ((dpi_x.max(72) * 100 + 48) / 96).clamp(100, 400);
            let primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0;
            list.push(MonitorWorkArea {
                index: 0,
                work_area: (
                    mi.rcWork.left,
                    mi.rcWork.top,
                    mi.rcWork.right,
                    mi.rcWork.bottom,
                ),
                scale_factor_x100: scale_x100,
                primary,
            });
        }
        BOOL(1)
    }

    let mut list: Vec<MonitorWorkArea> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM(&mut list as *mut Vec<MonitorWorkArea> as isize),
        );
    }
    list.sort_by_key(|m| (!m.primary, m.work_area.0, m.work_area.1));
    for (i, m) in list.iter_mut().enumerate() {
        m.index = i;
    }
    if list.is_empty() {
        list.push(MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        });
    }
    list
}

#[cfg(not(windows))]
pub fn enumerate_monitor_work_areas() -> Vec<MonitorWorkArea> {
    vec![MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }]
}

#[cfg(test)]
mod tests {
    use super::super::paw_layout::resolve_free_stay_placement;
    use super::*;

    #[test]
    fn shared_edges_on_three_displays_use_the_side_approached() {
        use crate::config::EdgeDock;
        use super::super::geometry::{classify_drag_edge_preview, DragEdgePreview};

        let primary = MonitorWorkArea { index: 0, work_area: (0, 0, 1920, 1080), scale_factor_x100: 100, primary: true };
        let middle = MonitorWorkArea { index: 1, work_area: (-1920, 0, 0, 1080), ..primary };
        let far = MonitorWorkArea { index: 2, work_area: (-4480, -232, -1920, 1368), scale_factor_x100: 150, ..middle };
        let cache = MonitorWorkAreaCache { generation: 0, areas: vec![primary, middle, far].into() };
        for (from, under_cursor, cursor, side) in [
            (middle, primary, (4, 400), EdgeDock::Right),
            (primary, middle, (-3, 400), EdgeDock::Left),
            (far, middle, (-1901, 650), EdgeDock::Right),
            (middle, far, (-1926, 650), EdgeDock::Left),
            (far, far, (-4478, -100), EdgeDock::Left),
            (primary, primary, (1918, 750), EdgeDock::Right),
        ] {
            let target = cache.pet_drag_monitor(cursor, Some(under_cursor.work_area), Some(from));
            assert_eq!(target, from);
            let anchor = target.interior_point(cursor);
            assert_eq!(cache.pet_drag_monitor(anchor, None, None), from);
            assert_eq!(classify_drag_edge_preview(anchor, target.work_area, target.display_scale(), None, true),
                Some(DragEdgePreview::Dock(side)));
            assert_eq!(classify_drag_edge_preview(anchor, target.work_area, target.display_scale(), None, false), None);
        }
        let crossed = cache.pet_drag_monitor((-1850, 650), Some(middle.work_area), Some(far));
        assert_eq!(crossed, middle);
        assert_eq!(classify_drag_edge_preview((-1800, 650), middle.work_area, 1.0, Some(EdgeDock::Left), true),
            Some(DragEdgePreview::UndockToDesktop));
        assert_eq!(cache.pet_drag_monitor((-1924, 650), Some(far.work_area), Some(crossed)), middle);
        assert_eq!(cache.pet_drag_monitor((-1924, -100), Some(far.work_area), Some(middle)), far);
    }

    #[test]
    fn stacked_monitors_keep_bottom_docks_only_along_the_shared_span() {
        let upper = MonitorWorkArea { index: 1, work_area: (-600, -1080, 1320, 0), scale_factor_x100: 125, primary: false };
        let lower = MonitorWorkArea { index: 0, work_area: (0, 0, 1920, 1040), scale_factor_x100: 100, primary: true };
        let cache = MonitorWorkAreaCache { generation: 0, areas: vec![lower, upper].into() };
        assert_eq!(cache.pet_drag_monitor((450, 3), Some(lower.work_area), Some(upper)), upper);
        assert_eq!(upper.interior_point((450, 3)), (450, -1));
        assert_eq!(cache.pet_drag_monitor((1500, 3), Some(lower.work_area), Some(upper)), lower);
        assert_eq!(cache.pet_drag_monitor((450, 60), Some(lower.work_area), Some(upper)), lower);
        let disconnected = MonitorWorkAreaCache { generation: 1, areas: vec![lower].into() };
        assert_eq!(disconnected.pet_drag_monitor((450, 3), Some(lower.work_area), Some(upper)), lower);
    }

    #[test]
    fn cached_monitor_layout_handles_crossing_dpi_and_disconnects() {
        use crate::shell::paw_physics::monitor_for_screen_px;

        let primary = MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        };
        let left = MonitorWorkArea {
            index: 1,
            work_area: (-2560, 0, 0, 1400),
            scale_factor_x100: 150,
            primary: false,
        };
        let mut cache = MonitorWorkAreaCache {
            generation: 0,
            areas: vec![primary, left].into(),
        };
        let original = cache.snapshot();
        let placement = |center, areas: &[MonitorWorkArea]| {
            resolve_free_stay_placement(
                [0.5, 0.5],
                None,
                Some(center),
                areas,
                58.0,
                52.0,
                false,
                320.0,
                180.0,
                None,
            )
        };
        assert!(!cache.refresh_for_generation(0, || panic!("stable desktops must not enumerate")));
        assert_eq!(placement((500, 500), &original).monitor_ppp, 1.0);
        let landed = placement((-800, 500), &cache.snapshot());
        assert_eq!(landed.resolved_monitor, 1);
        assert_eq!(landed.monitor_ppp, 1.5);
        assert!(landed.win_x_px < 0);
        assert!(Arc::ptr_eq(&original, &cache.snapshot()));

        assert!(!cache.refresh_for_generation(1, || vec![primary, left]));
        assert!(Arc::ptr_eq(&original, &cache.snapshot()));
        let resized = MonitorWorkArea {
            scale_factor_x100: 175,
            work_area: (-2560, 38, 0, 1400),
            ..left
        };
        assert!(cache.refresh_for_generation(2, || vec![primary, resized]));
        assert_eq!(placement((-800, 500), &cache.snapshot()).monitor_ppp, 1.75);
        assert_eq!(monitor_for_screen_px(&original, -800, 500), left);
        assert!(cache.refresh_for_generation(3, || vec![primary]));
        assert_eq!(
            placement((-800, 500), &cache.snapshot()).resolved_monitor,
            0
        );
    }
}
