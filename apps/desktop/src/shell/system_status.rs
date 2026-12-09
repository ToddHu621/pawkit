//! 系统主音量、静音、大写/数字锁定、音频输出切换、输入法中英文模式、麦克风/摄像头隐私占用、
//! 网络连接状态、本机电源电量及 USB 可移动磁盘插拔的本机观察。
//! 采样、WinRT/Win32 事件窗口与注册表监听均与界面线程分离。

#[allow(dead_code)]
mod ime_hotkey;
mod model;
#[cfg(windows)]
mod win_env_audio;
#[cfg(windows)]
mod win_hooks_ime;
#[cfg(windows)]
mod win_privacy_reg;
mod win_worker;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(crate) use model::{
    drive_letters_from_unitmask, friendly_privacy_app_name, ime_mode_from_status,
    is_chinese_lang_id, AudioOutput, ExtendedSystemObservation, ImeMode, InputLampState,
    NetworkKind, NetworkState, PowerSnapshot, PrivacyUsage, SystemEnvSnapshot, SystemObservation,
    SystemStatus, SystemWatchConfig, UsbDriveEvent,
};
pub(crate) use win_worker::SystemStatusObserver;

#[cfg(test)]
use model::{normalize_privacy_apps, strip_exe_suffix, watcher_retry_delay, IME_CMODE_NATIVE};
