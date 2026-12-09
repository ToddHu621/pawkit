//! Windows Core Audio WASAPI + IPolicyConfig + 进程图标提取实现。

use super::*;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use std::ffi::c_void;
use std::marker::PhantomData;
use windows::{
    core::{GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, RPC_E_CHANGED_MODE, S_OK},
        Graphics::Gdi::{
            CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP,
            BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        },
        Media::Audio::{
            eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateActive,
            AudioSessionStateExpired, ERole, IAudioSessionControl2, IAudioSessionManager2,
            IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
            DEVICE_STATE_ACTIVE,
            Endpoints::{IAudioEndpointVolume, IAudioMeterInformation},
        },
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
                COINIT_MULTITHREADED, STGM_READ,
            },
            Threading::{
                OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::{
            Shell::{
                PropertiesSystem::PROPERTYKEY, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
                SHGFI_LARGEICON,
            },
            WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO},
        },
    },
};

// PKEY_Device_FriendlyName {a45c254e-df1c-4efd-8020-67d146a850e0}, pid 14
const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

pub(super) const SYSTEM_SOUNDS_KEY: &str = "__system_sounds__";
const ICON_CACHE_MAX: usize = 64;

struct ComScope {
    uninit: bool,
    _not_send: PhantomData<*mut ()>,
}

impl ComScope {
    fn enter() -> Option<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Some(Self {
                uninit: true,
                _not_send: PhantomData,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Some(Self {
                uninit: false,
                _not_send: PhantomData,
            })
        } else {
            None
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.uninit {
            unsafe { CoUninitialize() };
        }
    }
}

// ------------------------------------------------------------------------
// IPolicyConfig (用于一键切换 Windows 默认音频输出设备)
// ------------------------------------------------------------------------
const CLSID_POLICY_CONFIG_CLIENT: GUID =
    GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

type FnQueryInterface =
    unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
type FnAddRef = unsafe extern "system" fn(*mut c_void) -> u32;
type FnRelease = unsafe extern "system" fn(*mut c_void) -> u32;
type FnSetDefaultEndpoint =
    unsafe extern "system" fn(*mut c_void, *const u16, ERole) -> HRESULT;

#[repr(C)]
struct PolicyConfigVtbl {
    query_interface: FnQueryInterface,
    _add_ref: FnAddRef,
    release: FnRelease,
    _unused: [*const c_void; 10],
    set_default_endpoint: FnSetDefaultEndpoint,
}

struct PolicyConfig {
    raw: *mut c_void,
    vtbl: *const PolicyConfigVtbl,
}

impl PolicyConfig {
    fn new() -> Option<Self> {
        unsafe {
            let unknown: IUnknown =
                CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL).ok()?;
            let src = unknown.as_raw();
            let src_vtbl = *(src as *mut *const PolicyConfigVtbl);
            let mut raw: *mut c_void = std::ptr::null_mut();
            let hr = ((*src_vtbl).query_interface)(src, &IID_IPOLICY_CONFIG, &mut raw);
            if hr.is_err() || raw.is_null() {
                return None;
            }
            let vtbl = *(raw as *mut *const PolicyConfigVtbl);
            Some(Self { raw, vtbl })
        }
    }

    fn set_default_all_roles(&self, device_id: &str) {
        let mut wide: Vec<u16> = device_id.encode_utf16().collect();
        wide.push(0);
        unsafe {
            for role in [eConsole, eMultimedia, eCommunications] {
                let _ = ((*self.vtbl).set_default_endpoint)(self.raw, wide.as_ptr(), role);
            }
        }
    }
}

impl Drop for PolicyConfig {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { ((*self.vtbl).release)(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

fn owned_pwstr(ptr: PWSTR) -> Option<String> {
    let s = unsafe { ptr.to_string().ok() };
    unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
    s
}

fn device_id(dev: &IMMDevice) -> Option<String> {
    owned_pwstr(unsafe { dev.GetId().ok()? })
}

fn device_friendly_name(dev: &IMMDevice) -> String {
    unsafe {
        let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
            return String::new();
        };
        let Ok(val) = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) else {
            return String::new();
        };
        val.to_string().trim().to_owned()
    }
}

fn query_process_path(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return None;
        }
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

pub(super) fn friendly_app_name(exe_path: Option<&PathBuf>, session_display: &str) -> String {
    if let Some(stem) = exe_path.and_then(|p| p.file_stem()).and_then(|s| s.to_str()) {
        let lower = stem.to_ascii_lowercase();
        let mapped = match lower.as_str() {
            "wechat" | "weixin" => Some("微信"),
            "wechatappex" => Some("微信内页"),
            "wxwork" | "wecom" => Some("企业微信"),
            "qq" | "tim" => Some("QQ"),
            "dingtalk" => Some("钉钉"),
            "feishu" | "lark" => Some("飞书"),
            "wemeetapp" => Some("腾讯会议"),
            "zoom" => Some("Zoom"),
            "qqmusic" => Some("QQ音乐"),
            "cloudmusic" => Some("网易云音乐"),
            "kugou" => Some("酷狗音乐"),
            "kuwo" => Some("酷我音乐"),
            "qishui" | "sodamusic" => Some("汽水音乐"),
            "lx-music-desktop" => Some("落雪音乐"),
            "yesplaymusic" => Some("YesPlayMusic"),
            "spotify" => Some("Spotify"),
            "applemusic" => Some("Apple Music"),
            "chrome" => Some("Chrome"),
            "msedge" => Some("Edge"),
            "firefox" => Some("Firefox"),
            "brave" => Some("Brave"),
            "opera" => Some("Opera"),
            "arc" => Some("Arc"),
            "360chrome" | "360chromex" | "360se" => Some("360 浏览器"),
            "quark" => Some("夸克"),
            "bilibili" => Some("哔哩哔哩"),
            "douyin" => Some("抖音"),
            "potplayermini64" | "potplayermini" => Some("PotPlayer"),
            "vlc" => Some("VLC"),
            "discord" => Some("Discord"),
            "telegram" => Some("Telegram"),
            "obs64" | "obs32" => Some("OBS"),
            "steam" | "steamwebhelper" => Some("Steam"),
            "pawkit" => Some("小兜 Pawkit"),
            _ => None,
        };
        if let Some(name) = mapped {
            return name.to_string();
        }
    }
    let trimmed = session_display.trim();
    if !trimmed.is_empty() && !trimmed.starts_with('@') {
        return trimmed.to_string();
    }
    if let Some(stem) = exe_path.and_then(|p| p.file_stem()).and_then(|s| s.to_str()) {
        let mut chars = stem.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_uppercase(), chars.as_str());
        }
        return stem.to_string();
    }
    "未知应用".to_string()
}

/// 提取可执行文件 32×32 RGBA 图标（所有 HICON / HBITMAP / HDC 均严格清理，绝不泄漏 GDI 句柄）。
fn extract_exe_icon(path: &Path) -> Option<Arc<AppIconRgba>> {
    let mut wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
    wide.push(0);
    unsafe {
        let mut info = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            Default::default(),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res == 0 || info.hIcon.is_invalid() {
            return None;
        }
        let hicon = info.hIcon;
        let mut icon_info = ICONINFO::default();
        if GetIconInfo(hicon, &mut icon_info).is_err() {
            let _ = DestroyIcon(hicon);
            return None;
        }
        let color_bmp = icon_info.hbmColor;
        let mask_bmp = icon_info.hbmMask;
        let mut result = None;

        if !color_bmp.is_invalid() {
            let mut bm = BITMAP::default();
            if GetObjectW(
                color_bmp,
                std::mem::size_of::<BITMAP>() as i32,
                Some((&mut bm as *mut BITMAP).cast()),
            ) > 0
                && bm.bmWidth > 0
                && bm.bmHeight > 0
                && bm.bmWidth <= 128
                && bm.bmHeight <= 128
            {
                let w = bm.bmWidth as u32;
                let h = bm.bmHeight as u32;
                let hdc = CreateCompatibleDC(None);
                if !hdc.is_invalid() {
                    let mut bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: w as i32,
                            biHeight: -(h as i32), // top-down
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let mut buf = vec![0u8; (w * h * 4) as usize];
                    let lines = GetDIBits(
                        hdc,
                        color_bmp,
                        0,
                        h,
                        Some(buf.as_mut_ptr().cast()),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    );
                    let _ = DeleteDC(hdc);
                    if lines > 0 {
                        let mut any_alpha = false;
                        for px in buf.as_chunks_mut::<4>().0 {
                            px.swap(0, 2); // BGRA -> RGBA
                            if px[3] != 0 {
                                any_alpha = true;
                            }
                        }
                        if !any_alpha {
                            for px in buf.as_chunks_mut::<4>().0 {
                                if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                                    px[3] = 255;
                                }
                            }
                        }
                        result = Some(Arc::new(AppIconRgba {
                            width: w,
                            height: h,
                            rgba: buf,
                        }));
                    }
                }
            }
        }

        if !color_bmp.is_invalid() {
            let _ = DeleteObject(color_bmp);
        }
        if !mask_bmp.is_invalid() {
            let _ = DeleteObject(mask_bmp);
        }
        let _ = DestroyIcon(hicon);
        result
    }
}

fn find_device(enumerator: &IMMDeviceEnumerator, target_id: &str) -> Option<IMMDevice> {
    unsafe {
        if !target_id.is_empty() {
            let mut wide: Vec<u16> = target_id.encode_utf16().collect();
            wide.push(0);
            if let Ok(dev) = enumerator.GetDevice(PCWSTR(wide.as_ptr())) {
                return Some(dev);
            }
        }
        enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()
    }
}

/// 遍历指定设备的全部非过期音频会话，并提取与 `target_app_key` 匹配的 `(是否活跃, ISimpleAudioVolume)` 集合。
fn collect_app_volumes(
    device: &IMMDevice,
    target_app_key: &str,
) -> Vec<(bool, ISimpleAudioVolume)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return out;
        };
        let Ok(list) = mgr.GetSessionEnumerator() else {
            return out;
        };
        for idx in 0..list.GetCount().unwrap_or(0) {
            let Ok(ctrl) = list.GetSession(idx) else {
                continue;
            };
            let state = ctrl.GetState().unwrap_or(AudioSessionStateExpired);
            if state == AudioSessionStateExpired {
                continue;
            }
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            // 关键：IsSystemSoundsSession() 返回 S_OK 才是系统声音，返回 S_FALSE(非错误!) 表示普通应用会话！
            let is_sys = ctrl2.IsSystemSoundsSession() == S_OK || pid == 0;
            let key = if is_sys {
                SYSTEM_SOUNDS_KEY.to_string()
            } else {
                query_process_path(pid)
                    .map(|p| p.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_else(|| format!("pid:{pid}"))
            };
            if key == target_app_key {
                if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                    out.push((state == AudioSessionStateActive, vol));
                }
            }
        }
    }
    out
}

/// 对所有活动播放设备巡检并硬钳制音量天花板保护（任何外部推高立即压回上限）。
fn enforce_all_ceilings(
    enumerator: &IMMDeviceEnumerator,
    cfg: &VolumeMixerConfig,
    prev_master: &mut HashMap<String, (f32, bool)>,
) {
    let need_ceiling = cfg.has_any_active_ceiling();
    let track_keys_unmute = cfg.unmute.volume_keys;
    if !need_ceiling && !track_keys_unmute {
        return;
    }
    unsafe {
        let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return;
        };
        for i in 0..collection.GetCount().unwrap_or(0) {
            let Ok(dev) = collection.Item(i) else {
                continue;
            };
            let Some(id) = device_id(&dev) else {
                continue;
            };
            let Ok(ep) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(vol) = ep.GetMasterVolumeLevelScalar() else {
                continue;
            };
            let muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);

            // 外部音量键在静音态微调音量时的顺手解除静音处理
            if let Some(&(prev_vol, prev_muted)) = prev_master.get(&id) {
                if prev_muted
                    && muted
                    && (vol - prev_vol).abs() > 0.005
                    && cfg.unmute.allows(VolumeAdjustSource::VolumeKeys)
                {
                    let _ = ep.SetMute(false, std::ptr::null());
                }
            }

            let mut effective_vol = vol;
            if let Some(cap) = cfg.ceiling_for(&id) {
                if vol > cap + 0.002 {
                    let _ = ep.SetMasterVolumeLevelScalar(cap, std::ptr::null());
                    effective_vol = cap;
                }
            }
            let final_muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(muted);
            prev_master.insert(id, (effective_vol, final_muted));
        }
    }
}

fn poll_snapshot(
    enumerator: &IMMDeviceEnumerator,
    selected_device_id: &Option<String>,
    cfg: &VolumeMixerConfig,
    icon_cache: &mut HashMap<String, Option<Arc<AppIconRgba>>>,
) -> AudioMixerSnapshot {
    let mut snap = AudioMixerSnapshot {
        available: true,
        ..Default::default()
    };
    unsafe {
        let default_id = enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .ok()
            .and_then(|d| device_id(&d));

        let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return snap;
        };
        let mut active_dev_id: Option<String> = None;
        let mut all_devices: Vec<(String, String, String, IMMDevice)> = Vec::new();
        let count = collection.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(dev) = collection.Item(i) else {
                continue;
            };
            let Some(id) = device_id(&dev) else {
                continue;
            };
            let full_name = device_friendly_name(&dev);
            let (title, subtitle) = split_device_friendly_name(&full_name);
            let is_default = default_id.as_deref() == Some(id.as_str());
            let (mut volume, muted) = dev
                .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                .ok()
                .map(|ep| {
                    let mut v = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0).clamp(0.0, 1.0);
                    if let Some(cap) = cfg.ceiling_for(&id) {
                        if v > cap + 0.002 {
                            let _ = ep.SetMasterVolumeLevelScalar(cap, std::ptr::null());
                            v = cap;
                        }
                    }
                    let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    (v, m)
                })
                .unwrap_or((0.0, false));
            volume = volume.clamp(0.0, 1.0);
            let peak = if muted {
                0.0
            } else {
                dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)
                    .ok()
                    .and_then(|m| m.GetPeakValue().ok())
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0)
            };

            let matches_selected = selected_device_id.as_deref() == Some(id.as_str());
            if matches_selected || (active_dev_id.is_none() && is_default) {
                active_dev_id = Some(id.clone());
            }

            all_devices.push((id.clone(), title.clone(), subtitle.clone(), dev));
            snap.devices.push(AudioDeviceSnapshot {
                id,
                full_name,
                title,
                subtitle,
                is_default,
                volume,
                muted,
                peak,
            });
        }

        // 默认设备排最前
        snap.devices.sort_by(|a, b| {
            b.is_default
                .cmp(&a.is_default)
                .then_with(|| a.title.cmp(&b.title))
        });

        if active_dev_id.is_none() {
            active_dev_id = snap.devices.first().map(|d| d.id.clone());
        }

        if let Some(primary_id) = active_dev_id {
            snap.active_device_id = Some(primary_id.clone());
            let primary_title = all_devices
                .iter()
                .find(|(id, _, _, _)| *id == primary_id)
                .map(|(_, t, _, _)| t.as_str())
                .unwrap_or("");
            let mut grouped: HashMap<(String, String), AudioAppSession> = HashMap::new();

            // 同时扫描当前主设备全部会话 + 其他活动输出设备（例如蓝牙免提通信端上的微信语音通话）正在发声的应用会话
            for (dev_id, dev_title, dev_sub, dev) in &all_devices {
                let is_primary = *dev_id == primary_id;
                let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                let Ok(list) = mgr.GetSessionEnumerator() else {
                    continue;
                };
                for idx in 0..list.GetCount().unwrap_or(0) {
                    let Ok(ctrl) = list.GetSession(idx) else {
                        continue;
                    };
                    let state = ctrl.GetState().unwrap_or(AudioSessionStateExpired);
                    if state == AudioSessionStateExpired {
                        continue;
                    }
                    let active = state == AudioSessionStateActive;
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    let pid = ctrl2.GetProcessId().unwrap_or(0);
                    // 关键：IsSystemSoundsSession() 返回 S_OK 才是系统声音；返回 S_FALSE(1) 表示普通应用！
                    let is_sys = ctrl2.IsSystemSoundsSession() == S_OK || pid == 0;
                    // 非主设备上仅聚合正在活跃发声的非系统应用（例如微信通话走免提通信通道）
                    if !is_primary && (!active || is_sys) {
                        continue;
                    }
                    let exe_path = if is_sys {
                        None
                    } else {
                        query_process_path(pid)
                    };
                    let session_disp = ctrl
                        .GetDisplayName()
                        .ok()
                        .and_then(owned_pwstr)
                        .unwrap_or_default();
                    let app_key = if is_sys {
                        SYSTEM_SOUNDS_KEY.to_string()
                    } else {
                        exe_path
                            .as_ref()
                            .map(|p| p.to_string_lossy().to_ascii_lowercase())
                            .unwrap_or_else(|| format!("pid:{pid}"))
                    };
                    let display_name = if is_sys {
                        "系统声音".to_string()
                    } else {
                        friendly_app_name(exe_path.as_ref(), &session_disp)
                    };
                    let (vol, muted) = ctrl
                        .cast::<ISimpleAudioVolume>()
                        .ok()
                        .map(|sv| {
                            (
                                sv.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0),
                                sv.GetMute().map(|b| b.as_bool()).unwrap_or(false),
                            )
                        })
                        .unwrap_or((1.0, false));
                    let peak = if muted {
                        0.0
                    } else {
                        ctrl.cast::<IAudioMeterInformation>()
                            .ok()
                            .and_then(|m| m.GetPeakValue().ok())
                            .unwrap_or(0.0)
                            .clamp(0.0, 1.0)
                    };

                    let icon = if let Some(path) = exe_path.as_ref() {
                        if icon_cache.len() >= ICON_CACHE_MAX
                            && !icon_cache.contains_key(&app_key)
                        {
                            icon_cache.clear();
                        }
                        icon_cache
                            .entry(app_key.clone())
                            .or_insert_with(|| extract_exe_icon(path))
                            .clone()
                    } else {
                        None
                    };

                    let device_tag = (!is_primary).then(|| {
                        if dev_title == primary_title {
                            short_device_adapter_tag(dev_sub)
                                .unwrap_or_else(|| dev_title.clone())
                        } else {
                            dev_title.clone()
                        }
                    });
                    let group_key = (dev_id.clone(), app_key.clone());
                    grouped
                        .entry(group_key)
                        .and_modify(|e| {
                            // 优先采纳正在发声会话的真实音量与静音态，避免被同应用静默空闲标签页的 100% 覆盖
                            if active && !e.active {
                                e.volume = vol;
                                e.muted = muted;
                            } else if active == e.active {
                                e.volume = e.volume.max(vol);
                                e.muted = e.muted && muted;
                            }
                            e.peak = e.peak.max(peak);
                            e.active |= active;
                            e.session_count += 1;
                            if e.icon.is_none() && icon.is_some() {
                                e.icon = icon.clone();
                            }
                        })
                        .or_insert(AudioAppSession {
                            device_id: dev_id.clone(),
                            device_tag,
                            app_key,
                            display_name,
                            exe_path,
                            is_system: is_sys,
                            volume: vol,
                            muted,
                            peak,
                            session_count: 1,
                            active,
                            icon,
                        });
                }
            }

            let mut apps: Vec<AudioAppSession> = grouped.into_values().collect();
            // 正在发声的应用排最前（按音量活跃与峰值靠前），静默应用居中，系统声音置底
            apps.sort_by(|a, b| {
                let a_live = a.active || a.peak > 0.005;
                let b_live = b.active || b.peak > 0.005;
                a.is_system
                    .cmp(&b.is_system)
                    .then_with(|| b_live.cmp(&a_live))
                    .then_with(|| {
                        a.display_name
                            .to_ascii_lowercase()
                            .cmp(&b.display_name.to_ascii_lowercase())
                    })
            });
            snap.apps = apps;
        }
    }
    snap
}

fn handle_command(
    cmd: AudioMixerCommand,
    enumerator: &IMMDeviceEnumerator,
    cfg: &mut VolumeMixerConfig,
    selected_device_id: &mut Option<String>,
    prev_master: &mut HashMap<String, (f32, bool)>,
) -> bool {
    match cmd {
        AudioMixerCommand::SetMasterVolume {
            device_id,
            scalar,
            source,
        } => {
            let cap = cfg.ceiling_for(&device_id);
            let target = clamp_to_ceiling(scalar, cap);
            if let Some(dev) = find_device(enumerator, &device_id) {
                if let Ok(ep) = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
                {
                    unsafe {
                        let _ = ep.SetMasterVolumeLevelScalar(target, std::ptr::null());
                        if cfg.unmute.allows(source)
                            && ep.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                        {
                            let _ = ep.SetMute(false, std::ptr::null());
                        }
                        let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        prev_master.insert(device_id, (target, m));
                    }
                    return true;
                }
            }
        }
        AudioMixerCommand::StepMasterVolume {
            device_id,
            direction,
            source,
        } => {
            let cap = cfg.ceiling_for(&device_id);
            if let Some(dev) = find_device(enumerator, &device_id) {
                if let Ok(ep) = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
                {
                    unsafe {
                        let cur = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                        let next = step_scalar_volume(cur, direction, cfg, cap);
                        let _ = ep.SetMasterVolumeLevelScalar(next, std::ptr::null());
                        if cfg.unmute.allows(source)
                            && ep.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                        {
                            let _ = ep.SetMute(false, std::ptr::null());
                        }
                        let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        prev_master.insert(device_id, (next, m));
                    }
                    return true;
                }
            }
        }
        AudioMixerCommand::ToggleMasterMute { device_id } => {
            if let Some(dev) = find_device(enumerator, &device_id) {
                if let Ok(ep) = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
                {
                    unsafe {
                        let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        let _ = ep.SetMute(!cur, std::ptr::null());
                        let v = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                        prev_master.insert(device_id, (v, !cur));
                    }
                    return true;
                }
            }
        }
        AudioMixerCommand::SelectViewDevice { device_id } => {
            *selected_device_id = (!device_id.is_empty()).then_some(device_id);
            return true;
        }
        AudioMixerCommand::SetDefaultDevice { device_id } => {
            if let Some(policy) = PolicyConfig::new() {
                policy.set_default_all_roles(&device_id);
            }
            *selected_device_id = Some(device_id);
            return true;
        }
        AudioMixerCommand::SetAppVolume {
            device_id,
            app_key,
            scalar,
            source,
        } => {
            let target = scalar.clamp(0.0, 1.0);
            if let Some(dev) = find_device(enumerator, &device_id) {
                let vols = collect_app_volumes(&dev, &app_key);
                for (_, sv) in vols {
                    unsafe {
                        let _ = sv.SetMasterVolume(target, std::ptr::null());
                        if cfg.unmute.allows(source)
                            && sv.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                        {
                            let _ = sv.SetMute(false, std::ptr::null());
                        }
                    }
                }
                return true;
            }
        }
        AudioMixerCommand::StepAppVolume {
            device_id,
            app_key,
            direction,
            source,
        } => {
            if let Some(dev) = find_device(enumerator, &device_id) {
                let vols = collect_app_volumes(&dev, &app_key);
                // 以正在发声会话为基准计算统一目标音量，保持同应用多子会话严格同步不漂移
                let base_cur = vols
                    .iter()
                    .find(|(active, _)| *active)
                    .or_else(|| vols.first())
                    .map(|(_, sv)| unsafe { sv.GetMasterVolume().unwrap_or(1.0) })
                    .unwrap_or(1.0);
                let next = step_scalar_volume(base_cur, direction, cfg, None);
                for (_, sv) in vols {
                    unsafe {
                        let _ = sv.SetMasterVolume(next, std::ptr::null());
                        if cfg.unmute.allows(source)
                            && sv.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                        {
                            let _ = sv.SetMute(false, std::ptr::null());
                        }
                    }
                }
                return true;
            }
        }
        AudioMixerCommand::ToggleAppMute { device_id, app_key } => {
            if let Some(dev) = find_device(enumerator, &device_id) {
                let vols = collect_app_volumes(&dev, &app_key);
                let any_unmuted = vols
                    .iter()
                    .any(|(_, sv)| unsafe { !sv.GetMute().map(|b| b.as_bool()).unwrap_or(false) });
                for (_, sv) in vols {
                    unsafe {
                        let _ = sv.SetMute(any_unmuted, std::ptr::null());
                    }
                }
                return true;
            }
        }
        AudioMixerCommand::UpdateConfig(mut next) => {
            next.sanitize();
            *cfg = next;
            enforce_all_ceilings(enumerator, cfg, prev_master);
            return true;
        }
        AudioMixerCommand::SetUiVisible(_) | AudioMixerCommand::RefreshNow => {
            return true;
        }
    }
    false
}

#[cfg(test)]
pub(super) fn probe_once_for_test() -> AudioMixerSnapshot {
    let Some(_com) = ComScope::enter() else {
        return AudioMixerSnapshot::default();
    };
    let Ok(enumerator) = (unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }) else {
        return AudioMixerSnapshot::default();
    };
    let cfg = VolumeMixerConfig::default();
    let mut icon_cache = HashMap::new();
    poll_snapshot(&enumerator, &None, &cfg, &mut icon_cache)
}

pub fn worker_loop(
    mut cfg: VolumeMixerConfig,
    rx: mpsc::Receiver<AudioMixerCommand>,
    shared: Arc<Mutex<Arc<AudioMixerSnapshot>>>,
    stop: Arc<AtomicBool>,
    enabled: Arc<AtomicBool>,
    ui_visible: Arc<AtomicBool>,
    on_update: impl Fn() + Send + Sync + 'static,
) {
    cfg.sanitize();
    let Some(_com) = ComScope::enter() else {
        return;
    };
    let Ok(enumerator) = (unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }) else {
        return;
    };

    let mut selected_device_id: Option<String> = None;
    let mut icon_cache: HashMap<String, Option<Arc<AppIconRgba>>> = HashMap::new();
    let mut prev_master: HashMap<String, (f32, bool)> = HashMap::new();

    // 启动时仅在插件已启用时读取快照并执行上限保护
    if enabled.load(Ordering::Relaxed) {
        let initial = poll_snapshot(&enumerator, &selected_device_id, &cfg, &mut icon_cache);
        for d in &initial.devices {
            prev_master.insert(d.id.clone(), (d.volume, d.muted));
        }
        if let Ok(mut g) = shared.lock() {
            *g = Arc::new(initial);
        }
    }

    while !stop.load(Ordering::Relaxed) {
        let is_enabled = enabled.load(Ordering::Relaxed);
        let visible = is_enabled && ui_visible.load(Ordering::Relaxed);
        let wait_timeout = if !is_enabled {
            Duration::from_secs(60)
        } else if visible {
            Duration::from_millis(85)
        } else if cfg.has_any_active_ceiling() {
            Duration::from_millis(320)
        } else {
            Duration::from_secs(5)
        };

        let mut need_poll = visible;
        match rx.recv_timeout(wait_timeout) {
            Ok(cmd) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if enabled.load(Ordering::Relaxed) {
                    if handle_command(
                        cmd,
                        &enumerator,
                        &mut cfg,
                        &mut selected_device_id,
                        &mut prev_master,
                    ) {
                        need_poll = true;
                    }
                } else if let AudioMixerCommand::UpdateConfig(mut next) = cmd {
                    next.sanitize();
                    cfg = next;
                }
                while let Ok(more) = rx.try_recv() {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if enabled.load(Ordering::Relaxed) {
                        if handle_command(
                            more,
                            &enumerator,
                            &mut cfg,
                            &mut selected_device_id,
                            &mut prev_master,
                        ) {
                            need_poll = true;
                        }
                    } else if let AudioMixerCommand::UpdateConfig(mut next) = more {
                        next.sanitize();
                        cfg = next;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if stop.load(Ordering::Relaxed) {
            break;
        }
        if !enabled.load(Ordering::Relaxed) {
            continue;
        }

        if ui_visible.load(Ordering::Relaxed) || need_poll {
            let next = poll_snapshot(&enumerator, &selected_device_id, &cfg, &mut icon_cache);
            for d in &next.devices {
                prev_master.insert(d.id.clone(), (d.volume, d.muted));
            }
            let changed = shared
                .lock()
                .map(|mut g| {
                    let diff = **g != next;
                    if diff {
                        *g = Arc::new(next);
                    }
                    diff
                })
                .unwrap_or(false);
            if changed {
                on_update();
            }
        } else {
            enforce_all_ceilings(&enumerator, &cfg, &mut prev_master);
        }
    }
}
