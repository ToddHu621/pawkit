use super::model::{friendly_privacy_app_name, normalize_privacy_apps, PrivacyUsage};
use super::win_hooks_ime::{RegKey, WinEvent};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE};
use windows::Win32::System::Registry::{
    RegEnumKeyExW, RegNotifyChangeKeyValue, RegOpenKeyExW, RegQueryValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_NOTIFY, KEY_QUERY_VALUE, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, REG_QWORD, REG_VALUE_TYPE,
};

const MIC_CONSENT_PATH: PCWSTR = w!(
    "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone"
);
const CAM_CONSENT_PATH: PCWSTR = w!(
    "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam"
);
const LAST_USED_START: PCWSTR = w!("LastUsedTimeStart");
const LAST_USED_STOP: PCWSTR = w!("LastUsedTimeStop");

fn eq_wide_ascii_ignore_case(wide: &[u16], ascii: &str) -> bool {
    wide.len() == ascii.len()
        && wide
            .iter()
            .zip(ascii.bytes())
            .all(|(&w, b)| u8::try_from(w).is_ok_and(|wb| wb.eq_ignore_ascii_case(&b)))
}

unsafe fn read_reg_qword(key: HKEY, name: PCWSTR) -> Option<u64> {
    let mut value_type = REG_VALUE_TYPE::default();
    let mut buf = [0_u8; 8];
    let mut size = buf.len() as u32;
    let rc = RegQueryValueExW(
        key,
        name,
        None,
        Some(&mut value_type),
        Some(buf.as_mut_ptr()),
        Some(&mut size),
    );
    if rc == ERROR_SUCCESS && value_type == REG_QWORD && size == 8 {
        Some(u64::from_le_bytes(buf))
    } else {
        None
    }
}

unsafe fn is_consent_subkey_active(subkey: HKEY) -> bool {
    let Some(start) = read_reg_qword(subkey, LAST_USED_START) else {
        return false;
    };
    if start == 0 {
        return false;
    }
    read_reg_qword(subkey, LAST_USED_STOP) == Some(0)
}

unsafe fn scan_consent_group(parent: HKEY, non_packaged: bool, out: &mut Vec<String>) {
    let mut index = 0_u32;
    let mut name_buf = [0_u16; 512];
    loop {
        let mut name_len = name_buf.len() as u32;
        let rc = RegEnumKeyExW(
            parent,
            index,
            PWSTR(name_buf.as_mut_ptr()),
            &mut name_len,
            None,
            PWSTR::null(),
            None,
            None,
        );
        if rc == ERROR_NO_MORE_ITEMS {
            break;
        }
        index = index.wrapping_add(1);
        if rc == ERROR_MORE_DATA {
            continue;
        }
        if rc != ERROR_SUCCESS {
            break;
        }
        let slice = &name_buf[..name_len as usize];
        if !non_packaged && eq_wide_ascii_ignore_case(slice, "NonPackaged") {
            let mut child = HKEY::default();
            if RegOpenKeyExW(parent, PCWSTR(name_buf.as_ptr()), 0, KEY_READ, &mut child)
                == ERROR_SUCCESS
            {
                let _guard = RegKey(child);
                scan_consent_group(child, true, out);
            }
            continue;
        }

        let mut subkey = HKEY::default();
        if RegOpenKeyExW(
            parent,
            PCWSTR(name_buf.as_ptr()),
            0,
            KEY_QUERY_VALUE,
            &mut subkey,
        ) != ERROR_SUCCESS
        {
            continue;
        }
        let _guard = RegKey(subkey);
        if is_consent_subkey_active(subkey) {
            let raw_name = String::from_utf16_lossy(slice);
            let friendly = friendly_privacy_app_name(&raw_name, non_packaged);
            if !friendly.is_empty() {
                out.push(friendly);
            }
        }
    }
}

pub(super) struct ConsentKeyWatch {
    path: PCWSTR,
    key: Option<RegKey>,
    event: Option<WinEvent>,
    armed: bool,
}

impl ConsentKeyWatch {
    fn open(path: PCWSTR) -> Self {
        let mut watch = Self {
            path,
            key: None,
            // 手动重置事件：WaitForMultipleObjects 返回后事件保持触发态，
            // 避免与 WaitForSingleObject(0) 二次检查产生竞态丢失通知。
            event: WinEvent::new(true),
            armed: false,
        };
        watch.ensure_open_and_armed();
        watch
    }

    fn ensure_open_and_armed(&mut self) {
        if self.key.is_none() {
            let mut hkey = HKEY::default();
            let rc = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    self.path,
                    0,
                    KEY_READ | KEY_NOTIFY,
                    &mut hkey,
                )
            };
            if rc == ERROR_SUCCESS {
                self.key = Some(RegKey(hkey));
            }
        }
        if !self.armed {
            self.arm();
        }
    }

    fn arm(&mut self) {
        let (Some(key), Some(event)) = (self.key.as_ref(), self.event.as_ref()) else {
            self.armed = false;
            return;
        };
        let rc = unsafe {
            RegNotifyChangeKeyValue(
                key.0,
                true,
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                event.handle(),
                true,
            )
        };
        self.armed = rc == ERROR_SUCCESS;
        if !self.armed {
            self.key = None;
        }
    }

    pub(super) fn wait_handle(&self) -> Option<HANDLE> {
        self.armed
            .then(|| self.event.as_ref().map(WinEvent::handle))
            .flatten()
    }

    fn consume_if_signaled(&mut self) -> bool {
        let signaled = self.event.as_ref().is_some_and(WinEvent::is_signaled);
        if signaled {
            // 先重置事件再重新布防，最后读取注册表，保证读取窗口内的后续写入不会被吞掉。
            if let Some(event) = self.event.as_ref() {
                event.reset();
            }
            self.arm();
        }
        signaled
    }

    fn read_active_apps(&mut self) -> Vec<String> {
        self.ensure_open_and_armed();
        let Some(key) = self.key.as_ref() else {
            return Vec::new();
        };
        let mut apps = Vec::new();
        unsafe {
            scan_consent_group(key.0, false, &mut apps);
        }
        normalize_privacy_apps(apps)
    }
}

pub(super) struct PrivacyWatcher {
    pub(super) mic: ConsentKeyWatch,
    pub(super) cam: ConsentKeyWatch,
}

impl PrivacyWatcher {
    pub(super) fn open() -> Self {
        Self {
            mic: ConsentKeyWatch::open(MIC_CONSENT_PATH),
            cam: ConsentKeyWatch::open(CAM_CONSENT_PATH),
        }
    }

    pub(super) fn read_all(&mut self) -> PrivacyUsage {
        PrivacyUsage {
            mic_apps: self.mic.read_active_apps(),
            cam_apps: self.cam.read_active_apps(),
        }
    }

    pub(super) fn refresh_signaled(&mut self, current: &mut PrivacyUsage) -> bool {
        let mut updated = false;
        if self.mic.consume_if_signaled() || !self.mic.armed {
            current.mic_apps = self.mic.read_active_apps();
            updated = true;
        }
        if self.cam.consume_if_signaled() || !self.cam.armed {
            current.cam_apps = self.cam.read_active_apps();
            updated = true;
        }
        updated
    }
}
