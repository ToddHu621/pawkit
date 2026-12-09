//! Windows 音量混合器中的播放器独立音量控制（基于 `ISimpleAudioVolume` 会话接口）：
//! - 只操作与当前活跃播放器进程/UWP AUMID 匹配的音频会话，绝不修改 Windows 系统主音量；
//! - 所有 COM 读写均隔离在独立后台工作线程，并设置 2 秒硬超时，避免异常音频驱动拖垮音乐采样或 UI。

use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

const VOLUME_POLL_INTERVAL: Duration = Duration::from_millis(500);
const VOLUME_IO_TIMEOUT: Duration = Duration::from_secs(2);
const WORKER_QUEUE_CAP: usize = 8;

enum VolumeJob {
    Read {
        source: String,
        reply: mpsc::SyncSender<Option<(u32, bool)>>,
    },
    SetVolume {
        source: String,
        percent: u32,
        reply: mpsc::SyncSender<bool>,
    },
    SetMute {
        source: String,
        muted: bool,
        reply: mpsc::SyncSender<bool>,
    },
}

fn worker_tx() -> &'static mpsc::SyncSender<VolumeJob> {
    static TX: OnceLock<mpsc::SyncSender<VolumeJob>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<VolumeJob>(WORKER_QUEUE_CAP);
        let _ = std::thread::Builder::new()
            .name("pawkit-music-volume".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    match job {
                        VolumeJob::Read { source, reply } => {
                            let _ = reply.try_send(read_sync(&source));
                        }
                        VolumeJob::SetVolume {
                            source,
                            percent,
                            reply,
                        } => {
                            let _ = reply.try_send(set_volume_sync(&source, percent));
                        }
                        VolumeJob::SetMute {
                            source,
                            muted,
                            reply,
                        } => {
                            let _ = reply.try_send(set_mute_sync(&source, muted));
                        }
                    }
                }
            });
        tx
    })
}

fn wait_reply_bounded<T>(rx: mpsc::Receiver<T>, timeout: Duration, fallback: T) -> T {
    rx.recv_timeout(timeout).unwrap_or(fallback)
}

#[derive(Default)]
pub struct MusicVolumeReader {
    source: String,
    at: Option<Instant>,
    value: Option<(u32, bool)>,
    pending_rx: Option<mpsc::Receiver<Option<(u32, bool)>>>,
    pending_since: Option<Instant>,
}

impl MusicVolumeReader {
    /// 非阻塞轮询播放器音量：先回收后台工作线程已就绪的结果，必要时异步投递新的读取请求，绝不阻塞调用线程。
    pub fn poll(&mut self, source: &str) -> Option<(u32, bool)> {
        if let Some(rx) = self.pending_rx.as_ref() {
            match rx.try_recv() {
                Ok(val) => {
                    self.value = val;
                    self.pending_rx = None;
                    self.pending_since = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending_rx = None;
                    self.pending_since = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if self
                        .pending_since
                        .is_some_and(|since| since.elapsed() >= VOLUME_IO_TIMEOUT)
                    {
                        self.pending_rx = None;
                        self.pending_since = None;
                    }
                }
            }
        }

        let source_changed = self.source != source;
        if source_changed {
            self.source = source.to_string();
            self.value = None;
            self.pending_rx = None;
            self.pending_since = None;
            self.at = None;
        }

        if source.trim().is_empty() {
            self.value = None;
            return None;
        }

        let due = source_changed
            || self
                .at
                .is_none_or(|at| at.elapsed() >= VOLUME_POLL_INTERVAL);
        if due && self.pending_rx.is_none() {
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            if worker_tx()
                .try_send(VolumeJob::Read {
                    source: self.source.clone(),
                    reply: reply_tx,
                })
                .is_ok()
            {
                self.at = Some(Instant::now());
                self.pending_rx = Some(reply_rx);
                self.pending_since = Some(Instant::now());
            }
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
fn read_sync(source: &str) -> Option<(u32, bool)> {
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
fn set_volume_sync(source: &str, percent: u32) -> bool {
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
fn set_mute_sync(source: &str, muted: bool) -> bool {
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
fn read_sync(_source: &str) -> Option<(u32, bool)> {
    None
}

#[cfg(not(windows))]
fn set_volume_sync(_source: &str, _percent: u32) -> bool {
    false
}

#[cfg(not(windows))]
fn set_mute_sync(_source: &str, _muted: bool) -> bool {
    false
}

pub fn read(source: &str) -> Option<(u32, bool)> {
    if source.trim().is_empty() {
        return None;
    }
    let (tx, rx) = mpsc::sync_channel(1);
    if worker_tx()
        .try_send(VolumeJob::Read {
            source: source.to_string(),
            reply: tx,
        })
        .is_err()
    {
        return None;
    }
    wait_reply_bounded(rx, VOLUME_IO_TIMEOUT, None)
}

pub fn set_volume(source: &str, percent: u32) -> bool {
    if source.trim().is_empty() {
        return false;
    }
    let (tx, rx) = mpsc::sync_channel(1);
    if worker_tx()
        .try_send(VolumeJob::SetVolume {
            source: source.to_string(),
            percent,
            reply: tx,
        })
        .is_err()
    {
        return false;
    }
    wait_reply_bounded(rx, VOLUME_IO_TIMEOUT, false)
}

pub fn set_mute(source: &str, muted: bool) -> bool {
    if source.trim().is_empty() {
        return false;
    }
    let (tx, rx) = mpsc::sync_channel(1);
    if worker_tx()
        .try_send(VolumeJob::SetMute {
            source: source.to_string(),
            muted,
            reply: tx,
        })
        .is_err()
    {
        return false;
    }
    wait_reply_bounded(rx, VOLUME_IO_TIMEOUT, false)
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

    #[test]
    fn volume_reader_poll_is_non_blocking_and_bounded_wait_times_out() {
        let (_tx, rx) = mpsc::sync_channel::<bool>(1);
        let started = Instant::now();
        assert!(!wait_reply_bounded(rx, Duration::from_millis(25), false));
        assert!(started.elapsed() < Duration::from_millis(250));

        let mut reader = MusicVolumeReader::default();
        let t0 = Instant::now();
        let _ = reader.poll("peeko-missing-player.exe");
        assert!(
            t0.elapsed() < Duration::from_millis(100),
            "MusicVolumeReader::poll must return immediately without blocking on COM"
        );
    }
}
