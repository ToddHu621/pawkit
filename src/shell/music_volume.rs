//! Windows 音量混合器中的播放器独立音量控制（基于 `ISimpleAudioVolume` 会话接口）：
//! 只操作与当前活跃播放器进程/UWP AUMID 匹配的音频会话，绝不修改 Windows 系统主音量。

use std::time::{Duration, Instant};

#[derive(Default)]
pub struct MusicVolumeReader {
    source: String,
    at: Option<Instant>,
    value: Option<(u32, bool)>,
}

impl MusicVolumeReader {
    pub fn poll(&mut self, source: &str) -> Option<(u32, bool)> {
        if self.source != source
            || self
                .at
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(500))
        {
            self.source = source.to_string();
            self.at = Some(Instant::now());
            self.value = read(source);
        }
        self.value
    }
}

fn executable(source: &str) -> Option<String> {
    let source = source.trim().to_ascii_lowercase();
    match source.as_str() {
        "kugou" => Some("kugou.exe".into()),
        "qqmusic" => Some("qqmusic.exe".into()),
        "spotify" => Some("spotify.exe".into()),
        "汽水音乐" => Some("sodamusic.exe".into()),
        "网易云音乐" => Some("cloudmusic.exe".into()),
        _ if source.ends_with(".exe") && !source.contains(['\\', '/']) => Some(source),
        _ => None,
    }
}

#[cfg(windows)]
mod platform {
    use std::marker::PhantomData;
    use windows::{
        core::{Interface, PWSTR},
        Win32::{
            Foundation::{CloseHandle, RPC_E_CHANGED_MODE},
            Media::Audio::{
                eRender, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2,
                IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
            },
            Storage::Packaging::Appx::GetApplicationUserModelId,
            System::{
                Com::{
                    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL,
                    COINIT_MULTITHREADED,
                },
                Threading::{
                    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION,
                },
            },
        },
    };

    /// 调用作用域级 COM 套间守卫：严格保证所有 COM 接口对象在 `CoUninitialize` 之前析构。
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

    unsafe fn image_is(pid: u32, expected_exe: &str) -> bool {
        if pid == 0 {
            return false;
        }
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 32768];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(process);
        if !ok || len == 0 {
            return false;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit('\\')
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case(expected_exe))
    }

    fn matches(pid: u32, source: &str) -> bool {
        if let Some(exe) = super::executable(source) {
            return unsafe { image_is(pid, &exe) };
        }
        if pid == 0 || !source.contains('!') {
            return false;
        }
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut id = [0u16; 512];
            let mut length = id.len() as u32;
            let result = GetApplicationUserModelId(process, &mut length, PWSTR(id.as_mut_ptr()));
            let _ = CloseHandle(process);
            result.is_ok()
                && length > 0
                && (length as usize) <= id.len()
                && String::from_utf16_lossy(&id[..length as usize - 1])
                    .eq_ignore_ascii_case(source)
        }
    }

    unsafe fn collect_sessions(source: &str) -> Vec<ISimpleAudioVolume> {
        let mut volumes = Vec::new();
        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(
            &MMDeviceEnumerator,
            None,
            CLSCTX_ALL,
        ) else {
            return volumes;
        };
        let Ok(devices) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return volumes;
        };
        for d in 0..devices.GetCount().unwrap_or(0) {
            let Ok(device) = devices.Item(d) else {
                continue;
            };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else {
                continue;
            };
            for s in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(session) = sessions.GetSession(s) else {
                    continue;
                };
                if session.GetState().ok() == Some(AudioSessionStateExpired) {
                    continue;
                }
                let Ok(control) = session.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                if !control
                    .GetProcessId()
                    .ok()
                    .is_some_and(|pid| matches(pid, source))
                {
                    continue;
                }
                if let Ok(volume) = session.cast::<ISimpleAudioVolume>() {
                    volumes.push(volume);
                }
            }
        }
        volumes
    }

    pub fn with_sessions<T>(
        source: &str,
        default: T,
        f: impl FnOnce(&[ISimpleAudioVolume]) -> T,
    ) -> T {
        if source.trim().is_empty() {
            return default;
        }
        let Some(_com) = ComScope::enter() else {
            return default;
        };
        let volumes = unsafe { collect_sessions(source) };
        let result = f(&volumes);
        drop(volumes);
        result
    }
}

#[cfg(windows)]
pub fn read(source: &str) -> Option<(u32, bool)> {
    platform::with_sessions(source, None, |sessions| {
        sessions
            .iter()
            .filter_map(|session| unsafe {
                let vol = (session.GetMasterVolume().ok()? * 100.0).round() as u32;
                let muted = session.GetMute().ok()?.as_bool();
                Some((vol.min(100), muted))
            })
            .reduce(|a, b| (a.0.max(b.0), a.1 && b.1))
    })
}

#[cfg(windows)]
pub fn set_volume(source: &str, percent: u32) -> bool {
    platform::with_sessions(source, false, |sessions| {
        if sessions.is_empty() {
            return false;
        }
        let mut success = true;
        for session in sessions {
            let ok = unsafe {
                session
                    .SetMasterVolume(percent.min(100) as f32 / 100.0, std::ptr::null())
                    .is_ok()
                    && session.SetMute(false, std::ptr::null()).is_ok()
            };
            success &= ok;
        }
        success
    })
}

#[cfg(windows)]
pub fn set_mute(source: &str, muted: bool) -> bool {
    platform::with_sessions(source, false, |sessions| {
        if sessions.is_empty() {
            return false;
        }
        let mut success = true;
        for session in sessions {
            let ok = unsafe { session.SetMute(muted, std::ptr::null()).is_ok() };
            success &= ok;
        }
        success
    })
}

#[cfg(not(windows))]
pub fn read(_source: &str) -> Option<(u32, bool)> {
    None
}

#[cfg(not(windows))]
pub fn set_volume(_source: &str, _percent: u32) -> bool {
    false
}

#[cfg(not(windows))]
pub fn set_mute(_source: &str, _muted: bool) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_names_require_exact_executable_and_reject_partial() {
        for (source, exe) in [
            ("QQMusic.exe", "qqmusic.exe"),
            ("kugou", "kugou.exe"),
            ("汽水音乐", "sodamusic.exe"),
            ("cloudmusic.exe", "cloudmusic.exe"),
        ] {
            assert_eq!(executable(source).as_deref(), Some(exe));
        }
        for source in [
            "",
            "music",
            "QQMusic.exe.bak",
            r"C:\QQMusic.exe",
            "SpotifyAB.SpotifyMusic_123!Spotify",
        ] {
            assert_eq!(executable(source), None);
        }
    }

    #[test]
    fn unknown_player_volume_calls_are_safe_noops() {
        assert_eq!(read("peeko-missing-player.exe"), None);
        assert!(!set_volume("peeko-missing-player.exe", 75));
        assert!(!set_mute("", true));
    }
}
