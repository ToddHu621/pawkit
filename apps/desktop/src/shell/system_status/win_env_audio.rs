use super::model::{
    drive_letters_from_unitmask, AudioOutput, NetworkKind, NetworkState, PowerSnapshot,
};
use super::win_hooks_ime::WinEvent;
use std::cell::RefCell;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::core::{w, GUID, PCWSTR, PWSTR};
use windows::Foundation::EventRegistrationToken;
use windows::Networking::Connectivity::{
    ConnectionProfile, NetworkConnectivityLevel, NetworkInformation,
    NetworkStatusChangedEventHandler,
};
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IDeviceTopology, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    GetSystemPowerStatus, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
    HPOWERNOTIFY, SYSTEM_POWER_STATUS,
};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW, RegisterClassW,
    TranslateMessage, DBTF_MEDIA, DBTF_NET, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE,
    DBT_DEVTYP_VOLUME, DEVICE_NOTIFY_WINDOW_HANDLE, DEV_BROADCAST_HDR, DEV_BROADCAST_VOLUME, MSG,
    PBT_APMPOWERSTATUSCHANGE, PBT_POWERSETTINGCHANGE, PM_REMOVE, WM_DEVICECHANGE,
    WM_POWERBROADCAST, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

pub(super) const DRIVE_REMOVABLE: u32 = 2;
pub(super) const DRIVE_FIXED: u32 = 3;

// GUID_ACDC_POWER_SOURCE {5D3E9A59-E9D5-4B00-A6BD-FF34FF516548}
const GUID_ACDC_POWER_SOURCE: GUID = GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548);
// GUID_BATTERY_PERCENTAGE_REMAINING {A7AD8041-B45A-4CAE-87A3-EECBB468A9E1}
const GUID_BATTERY_PERCENTAGE_REMAINING: GUID =
    GUID::from_u128(0xa7ad8041_b45a_4cae_87a3_eecbb468a9e1);
// PKEY_Device_FriendlyName {a45c254e-df1c-4efd-8020-67d146a850e0}, pid 14
const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

struct PendingWindowEvents {
    power_changed: bool,
    usb_queue: Vec<(bool, String)>,
}

thread_local! {
    static WINDOW_EVENTS: RefCell<PendingWindowEvents> = const {
        RefCell::new(PendingWindowEvents {
            power_changed: false,
            usb_queue: Vec::new(),
        })
    };
}

fn classify_network_kind(profile: &ConnectionProfile) -> NetworkKind {
    if profile.IsWlanConnectionProfile() == Ok(true) {
        return NetworkKind::WiFi;
    }
    if profile.IsWwanConnectionProfile() == Ok(true) {
        return NetworkKind::Cellular;
    }
    match profile
        .NetworkAdapter()
        .ok()
        .and_then(|adapter| adapter.IanaInterfaceType().ok())
    {
        Some(71) => NetworkKind::WiFi,
        Some(6 | 26 | 62 | 69 | 117) => NetworkKind::Ethernet,
        Some(243 | 244) => NetworkKind::Cellular,
        _ => NetworkKind::Other,
    }
}

pub(super) fn read_network_state() -> NetworkState {
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return NetworkState::Disconnected;
    };
    let Ok(level) = profile.GetNetworkConnectivityLevel() else {
        return NetworkState::Disconnected;
    };
    if level == NetworkConnectivityLevel::None {
        return NetworkState::Disconnected;
    }
    let kind = classify_network_kind(&profile);
    if level == NetworkConnectivityLevel::InternetAccess {
        let name = if kind == NetworkKind::WiFi {
            profile
                .WlanConnectionProfileDetails()
                .ok()
                .and_then(|details| details.GetConnectedSsid().ok())
                .map(|ssid| ssid.to_string().trim().to_owned())
                .filter(|ssid| !ssid.is_empty())
                .or_else(|| {
                    profile
                        .ProfileName()
                        .ok()
                        .map(|n| n.to_string().trim().to_owned())
                        .filter(|n| !n.is_empty())
                })
                .unwrap_or_default()
        } else {
            profile
                .ProfileName()
                .ok()
                .map(|n| n.to_string().trim().to_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_default()
        };
        NetworkState::Connected { kind, name }
    } else {
        NetworkState::LocalOnly { kind }
    }
}

pub(super) struct NetworkWatcher {
    token: EventRegistrationToken,
}

impl NetworkWatcher {
    pub(super) fn register(wake: Arc<WinEvent>, dirty: Arc<AtomicBool>) -> Option<Self> {
        let handler = NetworkStatusChangedEventHandler::new(move |_| {
            dirty.store(true, Ordering::Release);
            wake.signal();
            Ok(())
        });
        let token = NetworkInformation::NetworkStatusChanged(&handler).ok()?;
        Some(Self { token })
    }
}

impl Drop for NetworkWatcher {
    fn drop(&mut self) {
        let _ = NetworkInformation::RemoveNetworkStatusChanged(self.token);
    }
}

pub(super) fn read_power_snapshot() -> Option<PowerSnapshot> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    if status.ACLineStatus == 255 && status.BatteryFlag == 255 {
        return None;
    }
    let ac_online = status.ACLineStatus == 1;
    let has_battery = status.BatteryFlag != 128 && status.BatteryFlag != 255;
    let battery_percent =
        (has_battery && status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent);
    let charging = has_battery && (ac_online || (status.BatteryFlag & 8) != 0);
    Some(PowerSnapshot {
        ac_online,
        has_battery,
        battery_percent,
        charging,
    })
}

pub(super) fn read_drive_type(drive: &str) -> u32 {
    let wide: Vec<u16> = drive.encode_utf16().chain(Some(0)).collect();
    unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) }
}

pub(super) fn read_volume_label(drive: &str) -> String {
    let wide: Vec<u16> = drive.encode_utf16().chain(Some(0)).collect();
    let mut buf = [0u16; 261];
    let ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(wide.as_ptr()),
            Some(&mut buf),
            None,
            None,
            None,
            None,
        )
        .is_ok()
    };
    if !ok {
        return String::new();
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_owned()
}

unsafe extern "system" fn status_event_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_POWERBROADCAST => {
            let ev = wparam.0 as u32;
            if ev == PBT_APMPOWERSTATUSCHANGE || ev == PBT_POWERSETTINGCHANGE {
                WINDOW_EVENTS.with(|cell| {
                    cell.borrow_mut().power_changed = true;
                });
                return LRESULT(1);
            }
        }
        WM_DEVICECHANGE => {
            let ev = wparam.0 as u32;
            if (ev == DBT_DEVICEARRIVAL || ev == DBT_DEVICEREMOVECOMPLETE) && lparam.0 != 0 {
                let hdr = &*(lparam.0 as *const DEV_BROADCAST_HDR);
                if hdr.dbch_devicetype == DBT_DEVTYP_VOLUME
                    && (hdr.dbch_size as usize) >= std::mem::size_of::<DEV_BROADCAST_VOLUME>()
                {
                    let vol = &*(lparam.0 as *const DEV_BROADCAST_VOLUME);
                    if (vol.dbcv_flags.0 & (DBTF_MEDIA.0 | DBTF_NET.0)) == 0 {
                        let arrived = ev == DBT_DEVICEARRIVAL;
                        let drives = drive_letters_from_unitmask(vol.dbcv_unitmask);
                        if !drives.is_empty() {
                            WINDOW_EVENTS.with(|cell| {
                                let mut state = cell.borrow_mut();
                                for drive in drives {
                                    state.usb_queue.push((arrived, drive));
                                }
                            });
                        }
                    }
                }
                return LRESULT(1);
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub(super) struct DeviceAndPowerWindow {
    hwnd: HWND,
    ac_notify: Option<HPOWERNOTIFY>,
    bat_notify: Option<HPOWERNOTIFY>,
}

impl DeviceAndPowerWindow {
    pub(super) fn create(watch_power: bool) -> Option<Self> {
        unsafe {
            let hinst = HINSTANCE(GetModuleHandleW(None).ok()?.0);
            let class = w!("PawkitSystemStatusEvents");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(status_event_wndproc),
                hInstance: hinst,
                lpszClassName: class,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            // 隐藏顶层无激活工具窗，确保能接收系统广播的 WM_DEVICECHANGE / WM_POWERBROADCAST；
            // 不调用 ShowWindow，无可见像素、不入任务栏、不抢焦点。
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                hinst,
                None,
            )
            .ok()?;
            let mut win = Self {
                hwnd,
                ac_notify: None,
                bat_notify: None,
            };
            win.set_power_notifications(watch_power);
            Some(win)
        }
    }

    pub(super) fn set_power_notifications(&mut self, enable: bool) {
        unsafe {
            if enable {
                if self.ac_notify.is_none() {
                    self.ac_notify = RegisterPowerSettingNotification(
                        HANDLE(self.hwnd.0),
                        &GUID_ACDC_POWER_SOURCE,
                        DEVICE_NOTIFY_WINDOW_HANDLE,
                    )
                    .ok();
                }
                if self.bat_notify.is_none() {
                    self.bat_notify = RegisterPowerSettingNotification(
                        HANDLE(self.hwnd.0),
                        &GUID_BATTERY_PERCENTAGE_REMAINING,
                        DEVICE_NOTIFY_WINDOW_HANDLE,
                    )
                    .ok();
                }
            } else {
                if let Some(h) = self.ac_notify.take() {
                    let _ = UnregisterPowerSettingNotification(h);
                }
                if let Some(h) = self.bat_notify.take() {
                    let _ = UnregisterPowerSettingNotification(h);
                }
            }
        }
    }
}

impl Drop for DeviceAndPowerWindow {
    fn drop(&mut self) {
        self.set_power_notifications(false);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
        WINDOW_EVENTS.with(|cell| {
            let mut state = cell.borrow_mut();
            state.power_changed = false;
            state.usb_queue.clear();
        });
    }
}

pub(super) fn pump_thread_messages() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub(super) fn drain_window_events() -> (bool, Vec<(bool, String)>) {
    WINDOW_EVENTS.with(|cell| {
        let mut state = cell.borrow_mut();
        let power_changed = std::mem::take(&mut state.power_changed);
        let usb_queue = std::mem::take(&mut state.usb_queue);
        (power_changed, usb_queue)
    })
}

pub(super) fn has_pending_window_events() -> bool {
    WINDOW_EVENTS.with(|cell| {
        let state = cell.borrow();
        state.power_changed || !state.usb_queue.is_empty()
    })
}

struct CachedOutput {
    id: String,
    friendly_name: String,
    volume: IAudioEndpointVolume,
    bluetooth: bool,
}

#[derive(Default)]
pub(super) struct AudioReader {
    enumerator: Option<IMMDeviceEnumerator>,
    endpoint: Option<CachedOutput>,
}

fn owned_com_string(value: PWSTR) -> Option<String> {
    let text = unsafe { value.to_string().ok() };
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    text
}

fn read_endpoint_friendly_name(device: &IMMDevice) -> String {
    unsafe {
        let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
            return String::new();
        };
        let Ok(prop) = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) else {
            return String::new();
        };
        prop.to_string().trim().to_owned()
    }
}

fn bluetooth_endpoint(device: &IMMDevice) -> bool {
    let adapter_id = unsafe {
        device
            .Activate::<IDeviceTopology>(CLSCTX_ALL, None)
            .ok()
            .and_then(|topology| topology.GetConnector(0).ok())
            .and_then(|connector| connector.GetDeviceIdConnectedTo().ok())
    }
    .and_then(owned_com_string);
    adapter_id.is_some_and(|id| {
        id.to_ascii_uppercase()
            .split(['\\', '#'])
            .any(|segment| {
                matches!(
                    segment,
                    "BTHENUM" | "BTHHFENUM" | "BTHLEDEVICE" | "BTHA2DP" | "BTHLEAUDIO"
                )
            })
    })
}

impl AudioReader {
    pub(super) fn read(&mut self) -> Option<AudioOutput> {
        if self.enumerator.is_none() {
            self.enumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };
        }
        let Some(device) = self.enumerator.as_ref().and_then(|enumerator| unsafe {
            enumerator
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .ok()
        }) else {
            self.enumerator = None;
            self.endpoint = None;
            return None;
        };
        let id = owned_com_string(unsafe { device.GetId().ok()? })?;
        if self
            .endpoint
            .as_ref()
            .is_none_or(|endpoint| endpoint.id != id)
        {
            self.endpoint = None;
            let friendly_name = read_endpoint_friendly_name(&device);
            self.endpoint = Some(CachedOutput {
                id,
                friendly_name,
                volume: unsafe { device.Activate(CLSCTX_ALL, None).ok()? },
                bluetooth: bluetooth_endpoint(&device),
            });
        }
        let endpoint = self.endpoint.as_ref()?;
        let percent = unsafe { endpoint.volume.GetMasterVolumeLevelScalar() }
            .ok()
            .filter(|sample| sample.is_finite());
        let muted = unsafe { endpoint.volume.GetMute() }.ok();
        if let (Some(percent), Some(muted)) = (percent, muted) {
            Some(AudioOutput {
                endpoint: endpoint.id.clone(),
                friendly_name: endpoint.friendly_name.clone(),
                percent: (percent.clamp(0.0, 1.0) * 100.0).round() as u8,
                muted: muted.as_bool(),
                bluetooth: endpoint.bluetooth,
            })
        } else {
            self.endpoint = None;
            None
        }
    }
}
