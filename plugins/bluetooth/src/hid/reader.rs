//! 2.4GHz 无线外设并发安全 HID 电量后台轮询器：
//! - 全局 `ACTIVE_READS` 原子并发槽锁（上限 `MAX_CONCURRENT_HID_READS = 4`）+ 同物理实例严格互斥，
//!   防止轮询与页面切换时重复向接收器发包造成外设卡顿或断连；
//! - 正常 60 秒轮询周期，单次失败退避 20 秒；单次 I/O 严格受限于 200ms 异步重叠超时。

use super::protocols::{
    build_compx_battery_query, build_endgame_battery_query, build_hyperx_battery_query,
    build_logitech_battery_query, build_logitech_feature_index_query, build_nuphy_battery_query,
    build_rapoo_battery_query, build_razer_battery_query, build_rog_battery_query,
    build_steelseries_battery_query, parse_compx_battery_reply, parse_endgame_battery_reply,
    parse_hyperx_battery_reply, parse_logitech_battery_status_1000,
    parse_logitech_battery_voltage_1001, parse_logitech_feature_index_reply,
    parse_logitech_unified_battery_1004, parse_nuphy_battery_reply, parse_rapoo_battery_reply,
    parse_razer_battery_reply, parse_rog_battery_reply, parse_steelseries_battery_reply,
    HidBatteryReading, HidProtocolKind,
};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub const MAX_CONCURRENT_HID_READS: usize = 4;
const POLL_SUCCESS_INTERVAL: Duration = Duration::from_secs(60);
const POLL_FAILURE_BACKOFF: Duration = Duration::from_secs(20);
pub const HID_FRESH_SECS: u64 = 180;

static ACTIVE_READS: AtomicUsize = AtomicUsize::new(0);

/// RAII 并发槽守卫：严格限制全进程同时在途 HID 读取不超过 `MAX_CONCURRENT_HID_READS` 路，
/// 并且同一设备 ID 不可重入。
pub(crate) struct HidReadSlotGuard {
    in_flight_ids: Arc<Mutex<HashSet<String>>>,
    device_id: String,
}

impl HidReadSlotGuard {
    pub fn try_acquire(in_flight_ids: &Arc<Mutex<HashSet<String>>>, device_id: &str) -> Option<Self> {
        let mut cur = ACTIVE_READS.load(Ordering::Acquire);
        loop {
            if cur >= MAX_CONCURRENT_HID_READS {
                return None;
            }
            match ACTIVE_READS.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
        let inserted = in_flight_ids
            .lock()
            .map(|mut set| set.insert(device_id.to_owned()))
            .unwrap_or(false);
        if !inserted {
            ACTIVE_READS.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Self {
            in_flight_ids: Arc::clone(in_flight_ids),
            device_id: device_id.to_owned(),
        })
    }
}

impl Drop for HidReadSlotGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = self.in_flight_ids.lock() {
            set.remove(&self.device_id);
        }
        ACTIVE_READS.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HidTarget {
    pub device_id: String,
    pub vid: u16,
    pub pid: u16,
    pub protocol: HidProtocolKind,
    pub shared_id: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedHidReading {
    pub battery: Option<HidBatteryReading>,
    pub product_name: Option<String>,
    pub read_at: Instant,
    pub updated_unix: i64,
}

impl CachedHidReading {
    pub fn is_fresh(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.read_at) <= Duration::from_secs(HID_FRESH_SECS)
    }
}

enum HidControl {
    Wake,
    Stop,
}

pub struct HidBatteryWorker {
    targets: Arc<Mutex<Vec<HidTarget>>>,
    readings: Arc<Mutex<HashMap<String, CachedHidReading>>>,
    ctrl: mpsc::Sender<HidControl>,
}

impl HidBatteryWorker {
    pub fn spawn(on_reading: impl Fn() + Send + 'static) -> Self {
        let targets: Arc<Mutex<Vec<HidTarget>>> = Arc::new(Mutex::new(Vec::new()));
        let readings: Arc<Mutex<HashMap<String, CachedHidReading>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let in_flight: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
        let (ctrl_tx, ctrl_rx) = mpsc::channel::<HidControl>();

        #[cfg(windows)]
        {
            let targets_bg = Arc::clone(&targets);
            let readings_bg = Arc::clone(&readings);
            let in_flight_bg = Arc::clone(&in_flight);
            let _ = std::thread::Builder::new()
                .name("pawkit-hid-battery".into())
                .spawn(move || {
                    let mut next_attempt: HashMap<String, Instant> = HashMap::new();
                    loop {
                        let snap = targets_bg
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        let active_ids: HashSet<&str> =
                            snap.iter().map(|t| t.device_id.as_str()).collect();
                        next_attempt.retain(|id, _| active_ids.contains(id.as_str()));
                        if let Ok(mut map) = readings_bg.lock() {
                            map.retain(|id, _| active_ids.contains(id.as_str()));
                        }

                        let mut any_changed = false;
                        for target in &snap {
                            match ctrl_rx.try_recv() {
                                Ok(HidControl::Stop) | Err(mpsc::TryRecvError::Disconnected) => {
                                    return;
                                }
                                Ok(HidControl::Wake) | Err(mpsc::TryRecvError::Empty) => {}
                            }
                            if target.protocol == HidProtocolKind::Generic && !target.shared_id {
                                continue;
                            }
                            let now = Instant::now();
                            if next_attempt
                                .get(&target.device_id)
                                .is_some_and(|&due| now < due)
                            {
                                continue;
                            }
                            let Some(_guard) =
                                HidReadSlotGuard::try_acquire(&in_flight_bg, &target.device_id)
                            else {
                                continue;
                            };
                            let proto_method = format!("{:?}", target.protocol);
                            let probe_guard = pawkit_core::probe_guard::ProbeGuard::global();
                            if probe_guard.is_stopped("hid", &target.device_id, &proto_method) {
                                continue;
                            }
                            let display_label =
                                format!("2.4G 外设 {:04X}:{:04X}", target.vid, target.pid);
                            let Some((reading, product_name)) = probe_guard.run_guarded(
                                "hid",
                                &target.device_id,
                                &proto_method,
                                &display_label,
                                || win_hid::probe_target_battery(target),
                            ) else {
                                continue;
                            };
                            if reading.is_some() {
                                probe_guard.mark_verified("hid", &target.device_id, &proto_method);
                            }
                            let finished = Instant::now();
                            let next_due = if reading.is_some() {
                                finished + POLL_SUCCESS_INTERVAL
                            } else {
                                finished + POLL_FAILURE_BACKOFF
                            };
                            next_attempt.insert(target.device_id.clone(), next_due);

                            if reading.is_some() || product_name.is_some() {
                                let entry = CachedHidReading {
                                    battery: reading,
                                    product_name,
                                    read_at: finished,
                                    updated_unix: crate::unix_now(),
                                };
                                if let Ok(mut map) = readings_bg.lock() {
                                    let changed = map.get(&target.device_id).is_none_or(|old| {
                                        old.battery != entry.battery
                                            || old.product_name != entry.product_name
                                    });
                                    map.insert(target.device_id.clone(), entry);
                                    any_changed |= changed;
                                }
                            }
                        }

                        if any_changed {
                            on_reading();
                        }

                        match ctrl_rx.recv_timeout(Duration::from_secs(10)) {
                            Ok(HidControl::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                                break;
                            }
                            Ok(HidControl::Wake) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                    }
                });
        }
        #[cfg(not(windows))]
        {
            let _ = (in_flight, ctrl_rx, on_reading);
        }

        Self {
            targets,
            readings,
            ctrl: ctrl_tx,
        }
    }

    pub fn sync_targets(&self, next: Vec<HidTarget>) {
        let changed = if let Ok(mut g) = self.targets.lock() {
            if *g != next {
                *g = next;
                true
            } else {
                false
            }
        } else {
            false
        };
        if changed {
            let _ = self.ctrl.send(HidControl::Wake);
        }
    }

    pub fn snapshot_readings(&self) -> HashMap<String, CachedHidReading> {
        self.readings
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

impl Drop for HidBatteryWorker {
    fn drop(&mut self) {
        let _ = self.ctrl.send(HidControl::Stop);
    }
}

#[cfg(windows)]
mod win_hid {
    use super::*;
    use std::ffi::c_void;
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
        SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE,
        DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows::Win32::Devices::HumanInterfaceDevice::{
        HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid,
        HidD_GetPreparsedData, HidD_GetProductString, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS,
        PHIDP_PREPARSED_DATA,
    };
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_OVERLAPPED,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};

    const HID_IO_TIMEOUT_MS: u32 = 200;

    struct SafeHandle(HANDLE);
    impl Drop for SafeHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    fn enumerate_hid_interface_paths() -> Vec<Vec<u16>> {
        let mut paths = Vec::new();
        unsafe {
            let guid: GUID = HidD_GetHidGuid();
            let Ok(hinfo) = SetupDiGetClassDevsW(
                Some(&guid),
                PCWSTR::null(),
                None,
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            ) else {
                return paths;
            };
            let mut idx = 0u32;
            loop {
                let mut if_data = SP_DEVICE_INTERFACE_DATA {
                    cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..Default::default()
                };
                if SetupDiEnumDeviceInterfaces(hinfo, None, &guid, idx, &mut if_data).is_err() {
                    break;
                }
                idx += 1;
                let mut req_size = 0u32;
                let _ = SetupDiGetDeviceInterfaceDetailW(
                    hinfo,
                    &if_data,
                    None,
                    0,
                    Some(&mut req_size),
                    None,
                );
                if req_size <= std::mem::size_of::<u32>() as u32 || req_size > 4096 {
                    continue;
                }
                let mut buf = vec![0u8; req_size as usize];
                let detail_ptr = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                (*detail_ptr).cbSize =
                    std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    hinfo,
                    &if_data,
                    Some(detail_ptr),
                    req_size,
                    None,
                    None,
                )
                .is_ok()
                {
                    let offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
                    let u16_len = (req_size as usize - offset) / 2;
                    let slice = std::slice::from_raw_parts(
                        buf.as_ptr().add(offset) as *const u16,
                        u16_len,
                    );
                    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                    let mut wide = slice[..end].to_vec();
                    wide.push(0);
                    paths.push(wide);
                }
            }
            let _ = SetupDiDestroyDeviceInfoList(hinfo);
        }
        paths
    }

    unsafe fn read_product_string(handle: HANDLE) -> Option<String> {
        let mut buf = [0u16; 128];
        let ok = HidD_GetProductString(
            handle,
            buf.as_mut_ptr() as *mut c_void,
            (buf.len() * 2) as u32,
        );
        if !ok.as_bool() {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
        (!s.is_empty()).then_some(s)
    }

    unsafe fn query_hid_caps(handle: HANDLE) -> Option<HIDP_CAPS> {
        let mut ppd = PHIDP_PREPARSED_DATA::default();
        if !HidD_GetPreparsedData(handle, &mut ppd).as_bool() {
            return None;
        }
        let mut caps = HIDP_CAPS::default();
        let ok = HidP_GetCaps(ppd, &mut caps).is_ok();
        let _ = HidD_FreePreparsedData(ppd);
        ok.then_some(caps)
    }

    unsafe fn overlapped_exchange(
        handle: HANDLE,
        out_report: &[u8],
        in_len: usize,
    ) -> Option<Vec<u8>> {
        let Ok(w_ev) = CreateEventW(None, true, false, PCWSTR::null()) else {
            return None;
        };
        let _w_ev_guard = SafeHandle(w_ev);
        let mut w_ov = OVERLAPPED {
            hEvent: w_ev,
            ..Default::default()
        };
        let mut written = 0u32;
        if WriteFile(handle, Some(out_report), Some(&mut written), Some(&mut w_ov)).is_err() {
            if GetLastError() != ERROR_IO_PENDING {
                return None;
            }
            if WaitForSingleObject(w_ev, HID_IO_TIMEOUT_MS) != WAIT_OBJECT_0 {
                let _ = CancelIo(handle);
                return None;
            }
            if GetOverlappedResult(handle, &w_ov, &mut written, false).is_err() {
                return None;
            }
        }

        let Ok(r_ev) = CreateEventW(None, true, false, PCWSTR::null()) else {
            return None;
        };
        let _r_ev_guard = SafeHandle(r_ev);
        let mut r_ov = OVERLAPPED {
            hEvent: r_ev,
            ..Default::default()
        };
        let mut buf = vec![0u8; in_len.max(64)];
        let mut read_n = 0u32;
        if ReadFile(handle, Some(&mut buf), Some(&mut read_n), Some(&mut r_ov)).is_err() {
            if GetLastError() != ERROR_IO_PENDING {
                return None;
            }
            if WaitForSingleObject(r_ev, HID_IO_TIMEOUT_MS) != WAIT_OBJECT_0 {
                let _ = CancelIo(handle);
                return None;
            }
            if GetOverlappedResult(handle, &r_ov, &mut read_n, false).is_err() {
                return None;
            }
        }
        if read_n == 0 {
            return None;
        }
        buf.truncate(read_n as usize);
        Some(buf)
    }

    unsafe fn probe_logitech_hidpp(handle: HANDLE, caps: &HIDP_CAPS) -> Option<HidBatteryReading> {
        // HID++ 2.0 专用 vendor usage page `0xFF00`
        if caps.UsagePage != 0xFF00 || caps.OutputReportByteLength < 7 {
            return None;
        }
        let out_len = caps.OutputReportByteLength as usize;
        let in_len = (caps.InputReportByteLength as usize).max(20);
        // 扫描接收器上的设备槽 1..=3（Bolt / Unifying / LIGHTSPEED）及直连 0xFF
        for dev_idx in [0x01u8, 0x02, 0x03, 0xFF] {
            for &(feat_id, parser) in &[
                (0x1004u16, parse_logitech_unified_battery_1004 as fn(&[u8]) -> Option<HidBatteryReading>),
                (0x1000u16, parse_logitech_battery_status_1000 as fn(&[u8]) -> Option<HidBatteryReading>),
                (0x1001u16, parse_logitech_battery_voltage_1001 as fn(&[u8]) -> Option<HidBatteryReading>),
            ] {
                let mut q = vec![0u8; out_len];
                let short_q = build_logitech_feature_index_query(dev_idx, feat_id, 0x0B);
                q[..7].copy_from_slice(&short_q);
                let Some(idx_reply) = overlapped_exchange(handle, &q, in_len) else {
                    continue;
                };
                let Some(feat_idx) = parse_logitech_feature_index_reply(&idx_reply, dev_idx) else {
                    continue;
                };
                let mut bq = vec![0u8; out_len];
                let short_bq = build_logitech_battery_query(dev_idx, feat_idx, 0x0B);
                bq[..7].copy_from_slice(&short_bq);
                if let Some(bat_reply) = overlapped_exchange(handle, &bq, in_len) {
                    if let Some(reading) = parser(&bat_reply) {
                        return Some(reading);
                    }
                }
            }
        }
        None
    }

    unsafe fn probe_vendor_report(
        handle: HANDLE,
        caps: &HIDP_CAPS,
        protocol: HidProtocolKind,
    ) -> Option<HidBatteryReading> {
        if caps.UsagePage < 0xFF00 {
            return None;
        }
        let in_len = (caps.InputReportByteLength as usize).max(65);
        match protocol {
            HidProtocolKind::LogitechHidpp => probe_logitech_hidpp(handle, caps),
            HidProtocolKind::CompX => {
                let q = build_compx_battery_query();
                let mut out = vec![0u8; (caps.OutputReportByteLength as usize).max(17)];
                out[..17].copy_from_slice(&q);
                overlapped_exchange(handle, &out, in_len)
                    .and_then(|r| parse_compx_battery_reply(&r))
            }
            HidProtocolKind::Rapoo => {
                let q = build_rapoo_battery_query();
                let mut out = vec![0u8; (caps.OutputReportByteLength as usize).max(17)];
                out[..17].copy_from_slice(&q);
                overlapped_exchange(handle, &out, in_len)
                    .and_then(|r| parse_rapoo_battery_reply(&r))
            }
            HidProtocolKind::Rog => {
                let q = build_rog_battery_query();
                let mut out = vec![0u8; (caps.OutputReportByteLength as usize).max(65)];
                out[..65].copy_from_slice(&q);
                overlapped_exchange(handle, &out, in_len)
                    .and_then(|r| parse_rog_battery_reply(&r))
            }
            HidProtocolKind::HyperX => {
                let q = build_hyperx_battery_query();
                let mut out = vec![0u8; (caps.OutputReportByteLength as usize).max(65)];
                out[..65].copy_from_slice(&q);
                overlapped_exchange(handle, &out, in_len)
                    .and_then(|r| parse_hyperx_battery_reply(&r))
            }
            HidProtocolKind::SteelSeries => {
                let q = build_steelseries_battery_query();
                let mut out = vec![0u8; (caps.OutputReportByteLength as usize).max(65)];
                out[..65].copy_from_slice(&q);
                overlapped_exchange(handle, &out, in_len)
                    .and_then(|r| parse_steelseries_battery_reply(&r))
            }
            HidProtocolKind::EndgameGear => {
                let q = build_endgame_battery_query();
                let mut out = vec![0u8; (caps.OutputReportByteLength as usize).max(65)];
                out[..65].copy_from_slice(&q);
                overlapped_exchange(handle, &out, in_len)
                    .and_then(|r| parse_endgame_battery_reply(&r))
            }
            HidProtocolKind::NuPhy => {
                let mut feat = build_nuphy_battery_query();
                if HidD_GetFeature(handle, feat.as_mut_ptr() as *mut c_void, feat.len() as u32)
                    .as_bool()
                {
                    if let Some(r) = parse_nuphy_battery_reply(&feat) {
                        return Some(r);
                    }
                }
                let out_len = (caps.OutputReportByteLength as usize).max(65);
                let mut out = vec![0u8; out_len];
                out[..65].copy_from_slice(&feat);
                overlapped_exchange(handle, &out, in_len)
                    .and_then(|r| parse_nuphy_battery_reply(&r))
            }
            HidProtocolKind::Razer => {
                let mut feat = build_razer_battery_query();
                if HidD_GetFeature(handle, feat.as_mut_ptr() as *mut c_void, feat.len() as u32)
                    .as_bool()
                {
                    return parse_razer_battery_reply(&feat);
                }
                None
            }
            HidProtocolKind::Generic => None,
        }
    }

    pub(super) fn probe_target_battery(target: &HidTarget) -> (Option<HidBatteryReading>, Option<String>) {
        let mut best_product: Option<String> = None;
        for path in enumerate_hid_interface_paths() {
            unsafe {
                // 先以 0 权限轻量探测 VID/PID 和产品名，避免无谓打开无关键盘鼠标接口
                let Ok(meta_h) = CreateFileW(
                    PCWSTR(path.as_ptr()),
                    0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAGS_AND_ATTRIBUTES(0),
                    None,
                ) else {
                    continue;
                };
                if meta_h == INVALID_HANDLE_VALUE {
                    continue;
                }
                let _meta_guard = SafeHandle(meta_h);
                let mut attrs = HIDD_ATTRIBUTES {
                    Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
                    ..Default::default()
                };
                if !HidD_GetAttributes(meta_h, &mut attrs).as_bool()
                    || attrs.VendorID != target.vid
                    || attrs.ProductID != target.pid
                {
                    continue;
                }
                if best_product.is_none() {
                    best_product = read_product_string(meta_h);
                }
                if target.protocol == HidProtocolKind::Generic {
                    continue;
                }
                let Some(caps) = query_hid_caps(meta_h) else {
                    continue;
                };
                if caps.UsagePage < 0xFF00 {
                    continue;
                }
                drop(_meta_guard);

                let Ok(io_h) = CreateFileW(
                    PCWSTR(path.as_ptr()),
                    (GENERIC_READ | GENERIC_WRITE).0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    None,
                ) else {
                    continue;
                };
                if io_h == INVALID_HANDLE_VALUE {
                    continue;
                }
                let _io_guard = SafeHandle(io_h);
                if let Some(reading) = probe_vendor_report(io_h, &caps, target.protocol) {
                    return (Some(reading), best_product);
                }
            }
        }
        (None, best_product)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hid_read_slot_guard_enforces_max_concurrency_and_per_device_exclusivity() {
        let in_flight = Arc::new(Mutex::new(HashSet::new()));
        let g1 = HidReadSlotGuard::try_acquire(&in_flight, "usb:a").expect("slot 1");
        assert!(
            HidReadSlotGuard::try_acquire(&in_flight, "usb:a").is_none(),
            "same device instance must not overlap reads"
        );
        let g2 = HidReadSlotGuard::try_acquire(&in_flight, "usb:b").expect("slot 2");
        let g3 = HidReadSlotGuard::try_acquire(&in_flight, "usb:c").expect("slot 3");
        let g4 = HidReadSlotGuard::try_acquire(&in_flight, "usb:d").expect("slot 4");
        assert!(
            HidReadSlotGuard::try_acquire(&in_flight, "usb:e").is_none(),
            "global concurrency must cap at MAX_CONCURRENT_HID_READS=4"
        );
        drop(g2);
        let g5 = HidReadSlotGuard::try_acquire(&in_flight, "usb:e")
            .expect("releasing slot must unblock next device");
        drop((g1, g3, g4, g5));
        assert_eq!(ACTIVE_READS.load(Ordering::Acquire), 0);
    }
}
