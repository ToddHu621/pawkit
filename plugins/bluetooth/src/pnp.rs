//! Windows 经典蓝牙 / BLE 发现、双模端点合并（MAC / ContainerId）与 PnP 电量聚合。

use crate::BtDeviceKind;

/// 从 WinRT `DeviceInformation.Id()` 提取规范化 12 位大写十六进制 MAC。
pub fn extract_bt_address(id: &str) -> String {
    id.rsplit('-')
        .next()
        .unwrap_or_default()
        .split('#')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_uppercase()
}

fn is_valid_mac12(s: &str) -> bool {
    s.len() == 12
        && s.bytes().all(|b| b.is_ascii_hexdigit())
        && !s.bytes().all(|b| b == b'0')
}

fn is_hex8(s: &str) -> bool {
    s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 严格解析 Windows PnP 设备实例 ID 中的远端蓝牙 MAC：
/// - `BTHENUM\DEV_<MAC>`
/// - `BTHLE\DEV_<MAC>`
/// - `BTHLEDEVICE\..._<MAC>`
/// - `...&<MAC>_C<8hex>`
pub fn parse_pnp_remote_mac(instance_id: &str) -> Option<String> {
    let upper = instance_id.trim().to_ascii_uppercase();

    if let Some(rest) = upper
        .strip_prefix("BTHENUM\\DEV_")
        .or_else(|| upper.strip_prefix("BTHLE\\DEV_"))
    {
        let mac = rest.split(['\\', '&', '_']).next().unwrap_or_default();
        if is_valid_mac12(mac) {
            return Some(mac.to_string());
        }
    }

    if let Some(rest) = upper.strip_prefix("BTHLEDEVICE\\") {
        let hw_seg = rest.split('\\').next().unwrap_or_default();
        if let Some(tail) = hw_seg.rsplit('_').next() {
            if is_valid_mac12(tail) {
                return Some(tail.to_string());
            }
        }
    }

    for path_seg in upper.split('\\') {
        for token in path_seg.split('&') {
            if let Some((mac, suffix)) = token.rsplit_once("_C") {
                if is_valid_mac12(mac) && is_hex8(suffix) {
                    return Some(mac.to_string());
                }
            }
        }
    }

    None
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiscoveredBt {
    pub mac: String,
    pub winrt_id: String,
    pub container_id: Option<String>,
    pub name: String,
    pub kind: BtDeviceKind,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MergedBt {
    pub id: String,
    pub macs: Vec<String>,
    pub container_id: Option<String>,
    pub classic_winrt_id: Option<String>,
    pub ble_winrt_id: Option<String>,
    pub name: String,
    pub kind: BtDeviceKind,
}

#[cfg_attr(not(windows), allow(dead_code))]
fn prefers_ble_name(classic_name: &str, ble_name: &str) -> bool {
    let c = classic_name.trim();
    let b = ble_name.trim();
    if b.is_empty() {
        return false;
    }
    c.is_empty() || (c.starts_with("LE-") && !b.starts_with("LE-"))
}

/// 合并共享规范化 MAC 或 `DEVPKEY_Device_ContainerId` 的 Classic 与 BLE 端点。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn merge_bt_endpoints(
    classic: Vec<DiscoveredBt>,
    ble: Vec<DiscoveredBt>,
) -> Vec<MergedBt> {
    let mut merged: Vec<MergedBt> = Vec::new();
    for item in classic {
        if merged.iter().any(|m| {
            m.macs.iter().any(|mac| mac == &item.mac)
                || (item.container_id.is_some() && m.container_id == item.container_id)
        }) {
            continue;
        }
        merged.push(MergedBt {
            id: item.mac.clone(),
            macs: vec![item.mac],
            container_id: item.container_id,
            classic_winrt_id: Some(item.winrt_id),
            ble_winrt_id: None,
            name: item.name,
            kind: item.kind,
        });
    }

    for item in ble {
        let existing = merged.iter_mut().find(|m| {
            m.macs.iter().any(|mac| mac == &item.mac)
                || (item.container_id.is_some() && m.container_id == item.container_id)
        });
        if let Some(entry) = existing {
            if !entry.macs.iter().any(|mac| mac == &item.mac) {
                entry.macs.push(item.mac);
            }
            if entry.container_id.is_none() {
                entry.container_id = item.container_id;
            }
            if entry.ble_winrt_id.is_none() {
                entry.ble_winrt_id = Some(item.winrt_id);
            }
            if entry.kind == BtDeviceKind::Other && item.kind != BtDeviceKind::Other {
                entry.kind = item.kind;
            }
            if prefers_ble_name(&entry.name, &item.name) {
                entry.name = item.name;
            }
        } else {
            merged.push(MergedBt {
                id: item.mac.clone(),
                macs: vec![item.mac],
                container_id: item.container_id,
                classic_winrt_id: None,
                ble_winrt_id: Some(item.winrt_id),
                name: item.name,
                kind: item.kind,
            });
        }
    }

    merged.sort_by(|a, b| a.id.cmp(&b.id));
    merged
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PnpBatteryNode {
    pub mac: Option<String>,
    pub container_id: Option<String>,
    pub battery: u8,
}

/// 针对同一设备的所有匹配 PnP 节点（按 MAC 或 ContainerId）取最低电量 `.min()`。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn aggregate_pnp_batteries(
    devices: &[MergedBt],
    nodes: &[PnpBatteryNode],
) -> Vec<(String, u8)> {
    devices
        .iter()
        .filter_map(|dev| {
            let min_lvl = nodes
                .iter()
                .filter(|node| {
                    let mac_hit = node
                        .mac
                        .as_ref()
                        .is_some_and(|m| dev.macs.iter().any(|dm| dm == m));
                    let container_hit = node
                        .container_id
                        .as_ref()
                        .is_some_and(|c| dev.container_id.as_ref() == Some(c));
                    mac_hit || container_hit
                })
                .map(|node| node.battery)
                .min()?;
            Some((dev.id.clone(), min_lvl))
        })
        .collect()
}

fn contains_ascii_ci(wide: &[u16], needle: &[u8]) -> bool {
    if needle.is_empty() || wide.len() < needle.len() {
        return false;
    }
    wide.windows(needle.len()).any(|win| {
        win.iter().zip(needle.iter()).all(|(&w, &b)| {
            u8::try_from(w).is_ok_and(|wb| wb.eq_ignore_ascii_case(&b))
        })
    })
}

/// 零分配过滤 `CM_Register_Notification` 回调符号链接，仅唤醒蓝牙与 USB 外设相关接口事件。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_relevant_cm_symbolic_link(wide: &[u16]) -> bool {
    contains_ascii_ci(wide, b"BTH")
        || contains_ascii_ci(wide, b"USB#")
        || contains_ascii_ci(wide, b"USB\\")
}

#[cfg(windows)]
fn connected_aqs_filter(classic: bool) -> Result<windows::core::HSTRING, ()> {
    use windows::core::HSTRING;
    use windows::Devices::Bluetooth::{
        BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice,
    };

    let sel = if classic {
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)
            .map_err(|_| ())?
    } else {
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(
            BluetoothConnectionStatus::Connected,
        )
        .map_err(|_| ())?
    };
    Ok(HSTRING::from(format!(
        "({sel}) AND System.Devices.Aep.IsConnected:=System.StructuredQueryType.Boolean#True"
    )))
}

#[cfg(windows)]
struct WinRtBtWatcher {
    watcher: windows::Devices::Enumeration::DeviceWatcher,
    added_tok: windows::Foundation::EventRegistrationToken,
    removed_tok: windows::Foundation::EventRegistrationToken,
    updated_tok: windows::Foundation::EventRegistrationToken,
    enum_tok: windows::Foundation::EventRegistrationToken,
}

#[cfg(windows)]
impl WinRtBtWatcher {
    fn start(classic: bool, on_change: std::sync::Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        use windows::core::IInspectable;
        use windows::Devices::Enumeration::{
            DeviceInformation, DeviceInformationUpdate, DeviceWatcher,
        };
        use windows::Foundation::TypedEventHandler;

        let filter = connected_aqs_filter(classic).ok()?;
        let watcher = DeviceInformation::CreateWatcherAqsFilter(&filter).ok()?;
        let enumerated = Arc::new(AtomicBool::new(false));

        let cb_add = Arc::clone(&on_change);
        let enum_add = Arc::clone(&enumerated);
        let added_tok = watcher
            .Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
                move |_, _| {
                    if enum_add.load(Ordering::Acquire) {
                        cb_add();
                    }
                    Ok(())
                },
            ))
            .ok()?;

        let cb_rem = Arc::clone(&on_change);
        let removed_tok = match watcher.Removed(
            &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, _| {
                cb_rem();
                Ok(())
            }),
        ) {
            Ok(tok) => tok,
            Err(_) => {
                let _ = watcher.RemoveAdded(added_tok);
                return None;
            }
        };

        let cb_upd = on_change;
        let enum_upd = Arc::clone(&enumerated);
        let updated_tok = match watcher.Updated(
            &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, _| {
                if enum_upd.load(Ordering::Acquire) {
                    cb_upd();
                }
                Ok(())
            }),
        ) {
            Ok(tok) => tok,
            Err(_) => {
                let _ = watcher.RemoveAdded(added_tok);
                let _ = watcher.RemoveRemoved(removed_tok);
                return None;
            }
        };

        let enum_done = Arc::clone(&enumerated);
        let enum_tok = match watcher.EnumerationCompleted(
            &TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |_, _| {
                enum_done.store(true, Ordering::Release);
                Ok(())
            }),
        ) {
            Ok(tok) => tok,
            Err(_) => {
                let _ = watcher.RemoveAdded(added_tok);
                let _ = watcher.RemoveRemoved(removed_tok);
                let _ = watcher.RemoveUpdated(updated_tok);
                return None;
            }
        };

        if watcher.Start().is_err() {
            let _ = watcher.RemoveAdded(added_tok);
            let _ = watcher.RemoveRemoved(removed_tok);
            let _ = watcher.RemoveUpdated(updated_tok);
            let _ = watcher.RemoveEnumerationCompleted(enum_tok);
            return None;
        }

        Some(Self {
            watcher,
            added_tok,
            removed_tok,
            updated_tok,
            enum_tok,
        })
    }
}

#[cfg(windows)]
impl Drop for WinRtBtWatcher {
    fn drop(&mut self) {
        use windows::Devices::Enumeration::DeviceWatcherStatus;

        let _ = self.watcher.RemoveAdded(self.added_tok);
        let _ = self.watcher.RemoveRemoved(self.removed_tok);
        let _ = self.watcher.RemoveUpdated(self.updated_tok);
        let _ = self.watcher.RemoveEnumerationCompleted(self.enum_tok);
        if matches!(
            self.watcher.Status(),
            Ok(DeviceWatcherStatus::Started | DeviceWatcherStatus::EnumerationCompleted)
        ) {
            let _ = self.watcher.Stop();
        }
    }
}

#[cfg(windows)]
struct CmCallbackCtx {
    on_change: std::sync::Arc<dyn Fn() + Send + Sync>,
}

#[cfg(windows)]
struct CmDeviceNotifier {
    handle: windows::Win32::Devices::DeviceAndDriverInstallation::HCMNOTIFICATION,
    ctx: *mut CmCallbackCtx,
}

#[cfg(windows)]
unsafe impl Send for CmDeviceNotifier {}

#[cfg(windows)]
impl CmDeviceNotifier {
    fn register(on_change: std::sync::Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            CM_Register_Notification, CM_NOTIFY_ACTION,
            CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL,
            CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
            CM_NOTIFY_FILTER_FLAG_ALL_INTERFACE_CLASSES, CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            CR_SUCCESS, HCMNOTIFICATION,
        };

        unsafe extern "system" fn cm_callback(
            _hnotify: HCMNOTIFICATION,
            context: *const core::ffi::c_void,
            action: CM_NOTIFY_ACTION,
            eventdata: *const CM_NOTIFY_EVENT_DATA,
            eventdatasize: u32,
        ) -> u32 {
            if !matches!(
                action,
                CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL | CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL
            ) || context.is_null()
                || eventdata.is_null()
            {
                return 0;
            }
            let base = eventdata as usize;
            let link_ptr =
                core::ptr::addr_of!((*eventdata).u.DeviceInterface.SymbolicLink) as *const u16;
            let offset = (link_ptr as usize).saturating_sub(base);
            let max_u16 = (eventdatasize as usize).saturating_sub(offset) / 2;
            if max_u16 == 0 {
                return 0;
            }
            let slice = core::slice::from_raw_parts(link_ptr, max_u16.min(160));
            let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            if is_relevant_cm_symbolic_link(&slice[..len]) {
                let ctx = &*(context as *const CmCallbackCtx);
                (ctx.on_change)();
            }
            0
        }

        let filter = CM_NOTIFY_FILTER {
            cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
            Flags: CM_NOTIFY_FILTER_FLAG_ALL_INTERFACE_CLASSES,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            ..Default::default()
        };
        let ctx = Box::into_raw(Box::new(CmCallbackCtx { on_change }));
        let mut handle = HCMNOTIFICATION::default();
        let cr = unsafe {
            CM_Register_Notification(
                &filter,
                Some(ctx as *const core::ffi::c_void),
                Some(cm_callback),
                &mut handle,
            )
        };
        if cr != CR_SUCCESS || handle.is_invalid() {
            unsafe { drop(Box::from_raw(ctx)) };
            return None;
        }
        Some(Self { handle, ctx })
    }
}

#[cfg(windows)]
impl Drop for CmDeviceNotifier {
    fn drop(&mut self) {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            CM_Unregister_Notification, CR_SUCCESS,
        };
        // 仅在 CM_Unregister_Notification 返回 CR_SUCCESS（确保所有进行中回调已返回）时释放 ctx；
        // 若注销失败则有意泄漏极小上下文，避免回调悬空指针 UAF。
        unsafe {
            if CM_Unregister_Notification(self.handle) == CR_SUCCESS {
                drop(Box::from_raw(self.ctx));
            }
        }
    }
}

/// 组合 WinRT 蓝牙连接状态监听（Classic + BLE）与 Win32 PnP 接口变更监听（覆盖 2.4GHz USB 接收器）。
#[cfg(windows)]
pub(crate) struct BluetoothEventWatchers {
    _classic: Option<WinRtBtWatcher>,
    _ble: Option<WinRtBtWatcher>,
    _cm: Option<CmDeviceNotifier>,
}

#[cfg(windows)]
impl BluetoothEventWatchers {
    pub(crate) fn start(on_change: impl Fn() + Send + Sync + 'static) -> Self {
        let cb: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(on_change);
        let classic = WinRtBtWatcher::start(true, std::sync::Arc::clone(&cb));
        let ble = WinRtBtWatcher::start(false, std::sync::Arc::clone(&cb));
        let cm = CmDeviceNotifier::register(cb);
        Self {
            _classic: classic,
            _ble: ble,
            _cm: cm,
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self._classic.is_some() || self._ble.is_some() || self._cm.is_some()
    }
}

#[cfg(windows)]
fn format_nonzero_guid(guid: windows::core::GUID) -> Option<String> {
    let raw = guid.to_u128();
    (raw != 0).then(|| format!("{raw:032X}"))
}

/// 快速路径：仅执行 WinRT `FindAllAsyncAqsFilter` 并用名称即时分类，绝不在连接发现阶段阻塞于 `FromIdAsync`。
#[cfg(windows)]
pub(crate) fn query_transport_fast(
    classic: bool,
    cached: &[crate::BtDevice],
) -> Result<Vec<DiscoveredBt>, ()> {
    use windows::core::{Interface, HSTRING};
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::Foundation::IPropertyValue;

    let filter = connected_aqs_filter(classic)?;
    let op = DeviceInformation::FindAllAsyncAqsFilter(&filter).map_err(|_| ())?;
    let found = pawkit_core::runtime::wait_winrt_op_bounded(&op, 1200).ok_or(())?;

    let container_key = HSTRING::from("System.Devices.ContainerId");
    let mut out = Vec::new();
    for info in found {
        let Ok(id) = info.Id() else { continue };
        let Ok(name) = info.Name() else { continue };
        let name = name.to_string();
        if name.trim().is_empty() {
            continue;
        }
        let winrt_id = id.to_string();
        let address = extract_bt_address(&winrt_id);
        if address.is_empty() || out.iter().any(|d: &DiscoveredBt| d.mac == address) {
            continue;
        }
        let container_id = info
            .Properties()
            .ok()
            .and_then(|props| props.Lookup(&container_key).ok())
            .and_then(|val| val.cast::<IPropertyValue>().ok())
            .and_then(|pv| pv.GetGuid().ok())
            .and_then(format_nonzero_guid);

        let kind = if let Some(old) = cached
            .iter()
            .find(|old| old.id == address && old.name == name)
        {
            old.kind
        } else {
            crate::classify_device_kind(&name, classic, None)
        };
        out.push(DiscoveredBt {
            mac: address,
            winrt_id,
            container_id,
            name,
            kind,
        });
    }
    Ok(out)
}

/// 延迟补全阶段调用：查询 Classic CoD 或 BLE Appearance 以精细化未能仅凭名称识别的设备类型。
#[cfg(windows)]
pub(crate) fn probe_device_class(classic: bool, winrt_id: &str) -> Option<u32> {
    use windows::core::HSTRING;
    use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};

    let id = HSTRING::from(winrt_id);
    if classic {
        BluetoothDevice::FromIdAsync(&id)
            .ok()
            .and_then(|op| pawkit_core::runtime::wait_winrt_op_bounded(&op, 400))
            .and_then(|d| {
                let c = d.ClassOfDevice().ok().and_then(|c| c.RawValue().ok());
                let _ = d.Close();
                c
            })
    } else {
        BluetoothLEDevice::FromIdAsync(&id)
            .ok()
            .and_then(|op| pawkit_core::runtime::wait_winrt_op_bounded(&op, 400))
            .and_then(|d| {
                let c = d
                    .Appearance()
                    .ok()
                    .and_then(|c| c.RawValue().ok())
                    .map(u32::from);
                let _ = d.Close();
                c
            })
    }
}

#[cfg(windows)]
pub(crate) fn read_pnp_battery_nodes() -> Result<Vec<PnpBatteryNode>, ()> {
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows::Win32::Devices::Properties::{
        DEVPKEY_Device_ContainerId, DEVPROPKEY, DEVPROPTYPE, DEVPROP_TYPE_BYTE, DEVPROP_TYPE_GUID,
        DEVPROP_TYPE_UINT32,
    };
    use windows::Win32::Foundation::HWND;

    // DEVPKEY_Bluetooth_Battery {104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2
    const DEVPKEY_BT_BATTERY: DEVPROPKEY = DEVPROPKEY {
        fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
        pid: 2,
    };

    let mut nodes: Vec<PnpBatteryNode> = Vec::new();
    unsafe {
        let set = SetupDiGetClassDevsW(
            None,
            PCWSTR::null(),
            HWND::default(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
        .map_err(|_| ())?;

        for i in 0..u32::MAX {
            let mut data = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(set, i, &mut data).is_err() {
                break;
            }
            let mut buf = [0u16; 512];
            let mut need = 0u32;
            if SetupDiGetDeviceInstanceIdW(set, &data, Some(&mut buf), Some(&mut need)).is_err() {
                continue;
            }
            let char_len = (need as usize).min(buf.len()).saturating_sub(1);
            let inst = String::from_utf16_lossy(&buf[..char_len]);
            let upper = inst.to_ascii_uppercase();
            if !(upper.starts_with("BTHENUM\\")
                || upper.starts_with("BTHLE\\")
                || upper.starts_with("BTHLEDEVICE\\")
                || upper.starts_with("BTH\\")
                || upper.starts_with("HID\\"))
            {
                continue;
            }

            let mut ty = DEVPROPTYPE::default();
            let mut val = [0u8; 4];
            let mut size = 0u32;
            if SetupDiGetDevicePropertyW(
                set,
                &data,
                &DEVPKEY_BT_BATTERY,
                &mut ty,
                Some(&mut val),
                Some(&mut size),
                0,
            )
            .is_err()
            {
                continue;
            }
            let battery = if ty == DEVPROP_TYPE_BYTE && size == 1 && val[0] <= 100 {
                val[0]
            } else if ty == DEVPROP_TYPE_UINT32 && size == 4 {
                let v = u32::from_le_bytes(val);
                if v <= 100 {
                    v as u8
                } else {
                    continue;
                }
            } else {
                continue;
            };

            let mac = parse_pnp_remote_mac(&upper);
            let mut c_ty = DEVPROPTYPE::default();
            let mut c_buf = [0u8; 16];
            let mut c_size = 0u32;
            let container_id = if SetupDiGetDevicePropertyW(
                set,
                &data,
                &DEVPKEY_Device_ContainerId,
                &mut c_ty,
                Some(&mut c_buf),
                Some(&mut c_size),
                0,
            )
            .is_ok()
                && c_ty == DEVPROP_TYPE_GUID
                && c_size == 16
            {
                let d1 = u32::from_le_bytes([c_buf[0], c_buf[1], c_buf[2], c_buf[3]]);
                let d2 = u16::from_le_bytes([c_buf[4], c_buf[5]]);
                let d3 = u16::from_le_bytes([c_buf[6], c_buf[7]]);
                let d4 = [
                    c_buf[8], c_buf[9], c_buf[10], c_buf[11], c_buf[12], c_buf[13], c_buf[14],
                    c_buf[15],
                ];
                format_nonzero_guid(GUID::from_values(d1, d2, d3, d4))
            } else {
                None
            };

            if mac.is_some() || container_id.is_some() {
                nodes.push(PnpBatteryNode {
                    mac,
                    container_id,
                    battery,
                });
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }

    Ok(nodes)
}
