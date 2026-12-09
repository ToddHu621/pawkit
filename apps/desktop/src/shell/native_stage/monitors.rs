//! 显示器工作区、缩放比例与布局更新缓存。

use std::sync::{
    atomic::{AtomicU64, Ordering as AtomicOrdering},
    Arc,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY, WM_DEVICECHANGE, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_SETTINGCHANGE,
};

#[cfg(windows)]
use windows::core::PCWSTR;
#[cfg(windows)]
use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW,
    DISPLAY_DEVICEW, DISPLAY_DEVICE_ACTIVE, ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFOEXW,
};
#[cfg(windows)]
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

/// 显示器工作区与 DPI 信息。索引仅在当前显示布局内有效。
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

type Display = (MonitorWorkArea, Option<String>, u32);

/// 将 Windows 上报的显示器刷新率钳位到安全有效区间（0/1 表示系统默认，回退 60Hz）。
pub fn clamp_monitor_refresh_hz(raw: u32) -> u32 {
    if raw <= 1 {
        60
    } else {
        raw.clamp(30, 240)
    }
}

const PRIMARY_FALLBACK: MonitorWorkArea = MonitorWorkArea {
    index: 0,
    work_area: (0, 0, 1920, 1040),
    scale_factor_x100: 100,
    primary: true,
};

pub(crate) struct MonitorWorkAreaCache {
    generation: u64,
    areas: Arc<[MonitorWorkArea]>,
    display_ids: Vec<Option<String>>,
    refresh_rates_hz: Vec<u32>,
}

impl MonitorWorkAreaCache {
    pub(crate) fn new() -> Self {
        Self::from_displays(
            MONITOR_LAYOUT_GENERATION.load(AtomicOrdering::Relaxed),
            enumerate_displays(),
        )
    }

    fn from_displays(generation: u64, displays: Vec<Display>) -> Self {
        let mut areas = Vec::with_capacity(displays.len().max(1));
        let mut display_ids = Vec::with_capacity(displays.len());
        let mut refresh_rates_hz = Vec::with_capacity(displays.len().max(1));
        for (area, id, hz) in displays {
            areas.push(area);
            display_ids.push(id);
            refresh_rates_hz.push(clamp_monitor_refresh_hz(hz));
        }
        if areas.is_empty() {
            areas.push(PRIMARY_FALLBACK);
            refresh_rates_hz.push(60);
        }
        Self {
            generation,
            areas: areas.into(),
            display_ids,
            refresh_rates_hz,
        }
    }

    pub(crate) fn refresh(&mut self) -> bool {
        self.refresh_for_generation(
            MONITOR_LAYOUT_GENERATION.load(AtomicOrdering::Relaxed),
            enumerate_displays,
        )
    }

    fn refresh_for_generation(
        &mut self,
        generation: u64,
        enumerate: impl FnOnce() -> Vec<Display>,
    ) -> bool {
        if self.generation == generation {
            return false;
        }
        self.generation = generation;
        let displays = enumerate();
        // A display switch can briefly yield no monitor info. Keep the last usable layout.
        if displays.is_empty() {
            return false;
        }
        let mut areas = Vec::with_capacity(displays.len());
        let mut display_ids = Vec::with_capacity(displays.len());
        let mut refresh_rates_hz = Vec::with_capacity(displays.len());
        for (area, id, hz) in displays {
            areas.push(area);
            display_ids.push(id);
            refresh_rates_hz.push(clamp_monitor_refresh_hz(hz));
        }
        if self.areas.as_ref() == areas.as_slice()
            && self.display_ids == display_ids
            && self.refresh_rates_hz == refresh_rates_hz
        {
            return false;
        }
        self.areas = areas.into();
        self.display_ids = display_ids;
        self.refresh_rates_hz = refresh_rates_hz;
        true
    }

    pub(crate) fn refresh_hz(&self, index: usize) -> u32 {
        self.refresh_rates_hz.get(index).copied().unwrap_or(60)
    }

    #[cfg(test)]
    pub(crate) fn max_refresh_hz(&self) -> u32 {
        self.refresh_rates_hz.iter().copied().max().unwrap_or(60)
    }

    pub(crate) fn display_id(&self, index: usize) -> Option<&str> {
        self.display_ids.get(index).and_then(Option::as_deref)
    }

    /// The index is used for placement and the status is used by Settings.
    pub(crate) fn saved_display(
        &self,
        saved_index: Option<usize>,
        saved_id: Option<&str>,
    ) -> (Option<usize>, Option<bool>) {
        if self.display_ids.is_empty() {
            return (None, None);
        }
        if let Some(id) = saved_id {
            let index = self.display_ids.iter().position(|device| {
                device
                    .as_deref()
                    .is_some_and(|device| device.eq_ignore_ascii_case(id))
            });
            let known = index.is_some() || self.display_ids.iter().all(Option::is_some);
            return (index, known.then_some(index.is_some()));
        }
        let index = saved_index.filter(|&index| index < self.areas.len());
        (index, saved_index.map(|_| index.is_some()))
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
pub(super) fn note_monitor_layout_message(msg: u32) -> bool {
    // WM_SETTINGCHANGE also covers taskbar/work-area changes with identical resolution.
    let changed = matches!(
        msg,
        WM_DEVICECHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE
    );
    if changed {
        MONITOR_LAYOUT_GENERATION.fetch_add(1, AtomicOrdering::Relaxed);
    }
    changed
}

#[cfg(windows)]
fn monitor_device_id(source: &[u16; 32]) -> Option<String> {
    for index in 0.. {
        let mut device = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        let found = unsafe {
            EnumDisplayDevicesW(
                PCWSTR(source.as_ptr()),
                index,
                &mut device,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        };
        if !found.as_bool() {
            return None;
        }
        if device.StateFlags & DISPLAY_DEVICE_ACTIVE != 0 && device.DeviceID[0] != 0 {
            let length = device.DeviceID.iter()
                .position(|&unit| unit == 0)
                .unwrap_or(device.DeviceID.len());
            return Some(String::from_utf16_lossy(&device.DeviceID[..length]));
        }
    }
    None
}

#[cfg(windows)]
fn monitor_refresh_hz_for_device(source: &[u16; 32]) -> u32 {
    let mut dm = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let ok = unsafe {
        EnumDisplaySettingsW(PCWSTR(source.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool()
    };
    if ok {
        clamp_monitor_refresh_hz(dm.dmDisplayFrequency)
    } else {
        60
    }
}

#[cfg(windows)]
fn enumerate_displays() -> Vec<Display> {
    unsafe extern "system" fn enum_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lp: LPARAM,
    ) -> BOOL {
        let list = &mut *(lp.0 as *mut Vec<Display>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, std::ptr::from_mut(&mut info).cast()).as_bool() {
            let mi = info.monitorInfo;
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            let scale_x100 = ((dpi_x.max(72) * 100 + 48) / 96).clamp(100, 400);
            let primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0;
            let area = MonitorWorkArea {
                index: 0,
                work_area: (
                    mi.rcWork.left,
                    mi.rcWork.top,
                    mi.rcWork.right,
                    mi.rcWork.bottom,
                ),
                scale_factor_x100: scale_x100,
                primary,
            };
            let hz = monitor_refresh_hz_for_device(&info.szDevice);
            list.push((area, monitor_device_id(&info.szDevice), hz));
        }
        BOOL(1)
    }

    let mut list: Vec<Display> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM(&mut list as *mut Vec<Display> as isize),
        );
    }
    list.sort_by_key(|(m, _, _)| (!m.primary, m.work_area.0, m.work_area.1));
    for (index, (area, _, _)) in list.iter_mut().enumerate() {
        area.index = index;
    }
    list
}

#[cfg(not(windows))]
fn enumerate_displays() -> Vec<Display> {
    vec![(PRIMARY_FALLBACK, None, 60)]
}

pub fn enumerate_monitor_work_areas() -> Vec<MonitorWorkArea> {
    let mut areas: Vec<_> = enumerate_displays()
        .into_iter()
        .map(|(area, _, _)| area)
        .collect();
    if areas.is_empty() {
        areas.push(PRIMARY_FALLBACK);
    }
    areas
}

#[cfg(test)]
mod tests {
    use super::super::paw_layout::resolve_free_stay_placement;
    use super::*;

    fn areas_only(areas: &[MonitorWorkArea]) -> Vec<Display> {
        areas.iter().copied().map(|area| (area, None, 60)).collect()
    }

    #[test]
    fn saved_display_survives_reordering_and_reconnection() {
        let primary = PRIMARY_FALLBACK;
        let left = MonitorWorkArea {
            index: 1,
            work_area: (-1920, 0, 0, 1040),
            primary: false,
            ..primary
        };
        let secondary = MonitorWorkArea {
            index: 2,
            work_area: (1920, 0, 3840, 1040),
            ..left
        };
        let named = |area, name: &str| (area, Some(name.to_owned()), 144);
        let mut cache = MonitorWorkAreaCache::from_displays(
            0, vec![named(primary, "main"), named(left, "left"), named(secondary, "right")],
        );
        assert_eq!(cache.refresh_hz(0), 144);
        assert_eq!(cache.max_refresh_hz(), 144);
        assert_eq!(clamp_monitor_refresh_hz(0), 60);
        assert_eq!(clamp_monitor_refresh_hz(1), 60);
        assert_eq!(clamp_monitor_refresh_hz(24), 30);
        assert_eq!(clamp_monitor_refresh_hz(360), 240);
        assert_eq!(cache.saved_display(Some(2), None), (Some(2), Some(true)));
        assert!(!cache.refresh_for_generation(1, Vec::new));
        assert_eq!(cache.saved_display(Some(2), Some("right")), (Some(2), Some(true)));

        // The left screen was removed. The right display now has its old index.
        let shifted = MonitorWorkArea { index: 1, ..secondary };
        assert!(cache.refresh_for_generation(2, || vec![named(primary, "main"), named(shifted, "right")]));
        assert_eq!(cache.saved_display(Some(2), Some("RIGHT")), (Some(1), Some(true)));
        assert_eq!(cache.saved_display(Some(1), Some("left")), (None, Some(false)));
        assert_eq!(cache.saved_display(Some(2), None), (None, Some(false)));
        assert_eq!(cache.saved_display(None, None), (None, None));

        assert!(cache.refresh_for_generation(3, || vec![named(primary, "main"), (shifted, None, 60)]));
        assert_eq!(cache.saved_display(Some(2), Some("right")), (None, None));

        assert!(cache.refresh_for_generation(4, || {
            vec![named(primary, "main"), named(left, "left"), named(secondary, "right")]
        }));
        assert_eq!(cache.saved_display(Some(1), Some("left")), (Some(1), Some(true)));
        assert_eq!(cache.saved_display(Some(2), Some("right")), (Some(2), Some(true)));
    }

    #[test]
    fn shared_edges_on_three_displays_use_the_side_approached() {
        use crate::config::EdgeDock;
        use super::super::geometry::{classify_drag_edge_preview, DragEdgePreview};

        let primary = MonitorWorkArea { index: 0, work_area: (0, 0, 1920, 1080), scale_factor_x100: 100, primary: true };
        let middle = MonitorWorkArea { index: 1, work_area: (-1920, 0, 0, 1080), ..primary };
        let far = MonitorWorkArea { index: 2, work_area: (-4480, -232, -1920, 1368), scale_factor_x100: 150, ..middle };
        let cache = MonitorWorkAreaCache::from_displays(0, areas_only(&[primary, middle, far]));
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
        let cache = MonitorWorkAreaCache::from_displays(0, areas_only(&[lower, upper]));
        assert_eq!(cache.pet_drag_monitor((450, 3), Some(lower.work_area), Some(upper)), upper);
        assert_eq!(upper.interior_point((450, 3)), (450, -1));
        assert_eq!(cache.pet_drag_monitor((1500, 3), Some(lower.work_area), Some(upper)), lower);
        assert_eq!(cache.pet_drag_monitor((450, 60), Some(lower.work_area), Some(upper)), lower);
        let disconnected = MonitorWorkAreaCache::from_displays(1, areas_only(&[lower]));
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
        let mut cache = MonitorWorkAreaCache::from_displays(0, areas_only(&[primary, left]));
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

        assert!(!cache.refresh_for_generation(1, || areas_only(&[primary, left])));
        assert!(Arc::ptr_eq(&original, &cache.snapshot()));
        let resized = MonitorWorkArea {
            scale_factor_x100: 175,
            work_area: (-2560, 38, 0, 1400),
            ..left
        };
        assert!(cache.refresh_for_generation(2, || areas_only(&[primary, resized])));
        assert_eq!(placement((-800, 500), &cache.snapshot()).monitor_ppp, 1.75);
        assert_eq!(monitor_for_screen_px(&original, -800, 500), left);
        assert!(cache.refresh_for_generation(3, || areas_only(&[primary])));
        assert_eq!(
            placement((-800, 500), &cache.snapshot()).resolved_monitor,
            0
        );
    }
}
