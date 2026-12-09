//! Windows 10 20348+ / Windows 11 按进程 WASAPI 音频环回（`VAD\Process_Loopback`）与纯 Rust 实时频谱分析。
//!
//! - 严格按需运行：仅在音乐播放且胶囊/音乐页可见时于独立 MTA 线程激活目标播放器进程树环回；
//! - 音频采样仅驻留内存实时做 512 点 Radix-2 FFT 与 16 段对数频谱平滑，分析后立即丢弃，绝不落盘；
//! - 旧版 Windows 或目标进程无音频流时静默返回 `None`，UI 无缝回退至柔和律动动画。

use std::f32::consts::PI;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::{Duration, Instant};

pub const SPECTRUM_BANDS: usize = 16;
const FFT_SIZE: usize = 512;

/// 纯 Rust 零依赖 512 点实数音频流频谱分析器（Hann 窗 + Radix-2 Cooley-Tukey FFT + 16 段对数频带平滑）。
pub struct EqualizerAnalyzer {
    sample_rate: f32,
    ring: [f32; FFT_SIZE],
    write_pos: usize,
    filled: usize,
    bands: [f32; SPECTRUM_BANDS],
    peak_env: f32,
    window: [f32; FFT_SIZE],
}

impl EqualizerAnalyzer {
    pub fn new(sample_rate: u32) -> Self {
        let mut window = [0.0f32; FFT_SIZE];
        for (i, w) in window.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos());
        }
        Self {
            sample_rate: sample_rate.max(8000) as f32,
            ring: [0.0; FFT_SIZE],
            write_pos: 0,
            filled: 0,
            bands: [0.0; SPECTRUM_BANDS],
            peak_env: 0.12,
            window,
        }
    }

    /// 推入交错 PCM 浮点采样（立体声或单声道），下混为单声道环形缓冲。
    pub fn push_interleaved(&mut self, samples: &[f32], channels: usize) {
        let ch = channels.max(1);
        for frame in samples.chunks(ch) {
            let mut sum = 0.0f32;
            for &v in frame {
                sum += v;
            }
            self.ring[self.write_pos] = sum / frame.len() as f32;
            self.write_pos = (self.write_pos + 1) % FFT_SIZE;
            if self.filled < FFT_SIZE {
                self.filled += 1;
            }
        }
    }

    /// 执行一次 512 点 FFT 并平滑更新 16 个对数频带 `[0.0..=1.0]`。
    pub fn analyze(&mut self) -> [f32; SPECTRUM_BANDS] {
        if self.filled < FFT_SIZE / 2 {
            for b in &mut self.bands {
                *b *= 0.80;
            }
            return self.bands;
        }
        let mut re = [0.0f32; FFT_SIZE];
        let mut im = [0.0f32; FFT_SIZE];
        for (i, slot) in re.iter_mut().enumerate() {
            let idx = (self.write_pos + i) % FFT_SIZE;
            *slot = self.ring[idx] * self.window[i];
        }
        fft_in_place(&mut re, &mut im);

        let nyquist = self.sample_rate * 0.5;
        let min_hz = 55.0_f32;
        let max_hz = nyquist.min(14_000.0).max(min_hz + 100.0);
        let ratio = (max_hz / min_hz).powf(1.0 / SPECTRUM_BANDS as f32);
        let bin_hz = self.sample_rate / FFT_SIZE as f32;
        let half = FFT_SIZE / 2;

        let mut raw = [0.0f32; SPECTRUM_BANDS];
        let mut frame_max = 0.0f32;
        for (b, slot) in raw.iter_mut().enumerate() {
            let f0 = min_hz * ratio.powi(b as i32);
            let f1 = f0 * ratio;
            let lo = ((f0 / bin_hz).floor() as usize).clamp(1, half - 1);
            let hi = ((f1 / bin_hz).ceil() as usize).clamp(lo + 1, half);
            let mut acc = 0.0f32;
            for k in lo..hi {
                let mag = (re[k] * re[k] + im[k] * im[k]).sqrt() / (FFT_SIZE as f32 * 0.5);
                if mag > acc {
                    acc = mag;
                }
            }
            // 高频适度补偿以匹配人耳对数响度感受
            let tilt = 1.0 + (b as f32 / SPECTRUM_BANDS as f32) * 0.65;
            let val = acc * tilt;
            *slot = val;
            if val > frame_max {
                frame_max = val;
            }
        }

        // 自适应慢速 AGC 包络：安静曲目也有律动，爆音不过曝
        if frame_max > self.peak_env {
            self.peak_env = self.peak_env * 0.65 + frame_max * 0.35;
        } else {
            self.peak_env = (self.peak_env * 0.985).max(0.06);
        }
        let norm = self.peak_env.max(0.06);
        for (dst, src) in self.bands.iter_mut().zip(raw.iter()) {
            let target = ((*src / norm).sqrt()).clamp(0.0, 1.0);
            if target > *dst {
                *dst = *dst * 0.32 + target * 0.68;
            } else {
                *dst = *dst * 0.78 + target * 0.22;
            }
        }
        self.bands
    }
}

fn fft_in_place(re: &mut [f32; FFT_SIZE], im: &mut [f32; FFT_SIZE]) {
    let mut j = 0usize;
    for i in 1..FFT_SIZE {
        let mut bit = FFT_SIZE >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= FFT_SIZE {
        let half = len >> 1;
        let ang = -2.0 * PI / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let mut i = 0;
        while i < FFT_SIZE {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

struct SpectrumShared {
    want_active: AtomicBool,
    stop: AtomicBool,
    desired_source: Mutex<String>,
    latest: Mutex<Option<(Instant, [f32; SPECTRUM_BANDS])>>,
}

static GLOBAL_SPECTRUM: OnceLock<Arc<SpectrumShared>> = OnceLock::new();

fn shared_state() -> &'static Arc<SpectrumShared> {
    GLOBAL_SPECTRUM.get_or_init(|| {
        let state = Arc::new(SpectrumShared {
            want_active: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            desired_source: Mutex::new(String::new()),
            latest: Mutex::new(None),
        });
        #[cfg(windows)]
        {
            let bg = Arc::clone(&state);
            let _ = std::thread::Builder::new()
                .name("pawkit-wasapi-spectrum".into())
                .spawn(move || win::run_spectrum_worker(bg));
        }
        state
    })
}

/// 进程退出时通知后台频谱采样线程安全退出并释放 COM / DLL 资源。
#[allow(dead_code)]
pub fn shutdown_spectrum_worker() {
    if let Some(st) = GLOBAL_SPECTRUM.get() {
        st.want_active.store(false, Ordering::Relaxed);
        st.stop.store(true, Ordering::Release);
    }
}

/// 同步按需采集需求：仅在音乐播放中且频谱可见时传 `active = true` 与播放器来源名。
pub fn sync_spectrum_demand(active: bool, source: &str) {
    let st = shared_state();
    st.want_active.store(active, Ordering::Relaxed);
    if active {
        if let Ok(mut guard) = st.desired_source.try_lock() {
            if guard.as_str() != source {
                *guard = source.to_owned();
            }
        }
    }
}

/// 读取最近 350ms 内的实时 WASAPI 16 段频谱；若未采集或不支持则返回 `None`。
pub fn live_spectrum_bands() -> Option<[f32; SPECTRUM_BANDS]> {
    let st = GLOBAL_SPECTRUM.get()?;
    if !st.want_active.load(Ordering::Relaxed) {
        return None;
    }
    let guard = st.latest.lock().ok()?;
    let (at, bands) = (*guard)?;
    if at.elapsed() <= Duration::from_millis(380) {
        Some(bands)
    } else {
        None
    }
}

#[cfg(windows)]
mod win {
    use super::{EqualizerAnalyzer, SpectrumShared};
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};
    use windows::core::{w, GUID, HRESULT, IUnknown, Interface, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::Media::Audio::{
        IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVE_FORMAT_PCM,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    const SAMPLE_RATE: u32 = 44_100;
    const CHANNELS: u16 = 2;

    #[repr(C)]
    struct AudioClientProcessLoopbackParams {
        target_process_id: u32,
        process_loopback_mode: u32,
    }

    #[repr(C)]
    struct AudioClientActivationParams {
        activation_type: u32,
        process_loopback_params: AudioClientProcessLoopbackParams,
    }

    #[repr(C)]
    struct BlobPropVariant {
        vt: u16,
        res1: u16,
        res2: u16,
        res3: u16,
        cb_size: u32,
        #[cfg(target_pointer_width = "64")]
        _pad: u32,
        p_blob_data: *mut c_void,
    }

    // IActivateAudioInterfaceAsyncOperation vtable (IUnknown 0..2, GetActivateResult 3)
    #[repr(C)]
    struct ComObj {
        vtbl: *const *const c_void,
    }

    // 自定义轻型敏捷 IActivateAudioInterfaceCompletionHandler（实现 IUnknown + IAgileObject + ActivateCompleted）
    const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
    const IID_IAGILE_OBJECT: GUID = GUID::from_u128(0x94EA2B94_E9CC_49E0_C0FF_EE64CA8F5B90);
    const IID_ACTIVATE_HANDLER: GUID = GUID::from_u128(0x41D949AB_9862_444A_80F6_C261334DA5EB);
    const IID_IAUDIOCLIENT: GUID = GUID::from_u128(0x1CB9AD4C_DBFA_4C32_B178_C2F568A703B2);

    struct SendAudioClient(IAudioClient);
    // SAFETY: WASAPI `IAudioClient` is created and consumed exclusively within the MTA apartment.
    unsafe impl Send for SendAudioClient {}

    struct CompletionState {
        done: bool,
        hr: HRESULT,
        client: Option<SendAudioClient>,
    }

    #[repr(C)]
    struct HandlerVtbl {
        qi: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        activate_completed: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    struct ActivationHandler {
        vtbl: *const HandlerVtbl,
        ref_count: std::sync::atomic::AtomicU32,
        state: Arc<(Mutex<CompletionState>, Condvar)>,
    }

    static HANDLER_VTBL: HandlerVtbl = HandlerVtbl {
        qi: handler_qi,
        add_ref: handler_add_ref,
        release: handler_release,
        activate_completed: handler_completed,
    };

    unsafe extern "system" fn handler_qi(
        this: *mut c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if riid.is_null() || out.is_null() {
            return HRESULT(-2147467261); // E_POINTER
        }
        let id = *riid;
        if id == IID_IUNKNOWN || id == IID_IAGILE_OBJECT || id == IID_ACTIVATE_HANDLER {
            handler_add_ref(this);
            *out = this;
            HRESULT(0)
        } else {
            *out = std::ptr::null_mut();
            HRESULT(-2147467262) // E_NOINTERFACE
        }
    }

    unsafe extern "system" fn handler_add_ref(this: *mut c_void) -> u32 {
        let obj = &*(this as *const ActivationHandler);
        obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn handler_release(this: *mut c_void) -> u32 {
        let obj = &*(this as *const ActivationHandler);
        let prev = obj.ref_count.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(Box::from_raw(this as *mut ActivationHandler));
        }
        prev - 1
    }

    unsafe extern "system" fn handler_completed(
        this: *mut c_void,
        async_op: *mut c_void,
    ) -> HRESULT {
        let obj = &*(this as *const ActivationHandler);
        let mut res_hr = HRESULT(-1);
        let mut client: Option<IAudioClient> = None;
        if !async_op.is_null() {
            let vtbl = (*(async_op as *const ComObj)).vtbl;
            let get_res: unsafe extern "system" fn(
                *mut c_void,
                *mut HRESULT,
                *mut *mut c_void,
            ) -> HRESULT = std::mem::transmute(*vtbl.add(3));
            let mut unk_ptr: *mut c_void = std::ptr::null_mut();
            if get_res(async_op, &mut res_hr, &mut unk_ptr).is_ok()
                && res_hr.is_ok()
                && !unk_ptr.is_null()
            {
                let unk = IUnknown::from_raw(unk_ptr);
                client = unk.cast::<IAudioClient>().ok();
            }
        }
        let (lock, cv) = &*obj.state;
        if let Ok(mut st) = lock.lock() {
            st.done = true;
            st.hr = res_hr;
            st.client = client.map(SendAudioClient);
        }
        cv.notify_all();
        HRESULT(0)
    }

    type ActivateAudioInterfaceAsyncFn = unsafe extern "system" fn(
        device_interface_path: PCWSTR,
        riid: *const GUID,
        activation_params: *const BlobPropVariant,
        completion_handler: *mut c_void,
        activation_operation: *mut *mut c_void,
    ) -> HRESULT;

    struct LoadedActivateFn {
        hmod: windows::Win32::Foundation::HMODULE,
        func: ActivateAudioInterfaceAsyncFn,
    }

    impl Drop for LoadedActivateFn {
        fn drop(&mut self) {
            unsafe {
                let _ = windows::Win32::Foundation::FreeLibrary(self.hmod);
            }
        }
    }

    fn load_activate_fn() -> Option<LoadedActivateFn> {
        unsafe {
            let hmod = LoadLibraryW(w!("Mmdevapi.dll")).ok()?;
            let Some(proc) = GetProcAddress(hmod, windows::core::s!("ActivateAudioInterfaceAsync")) else {
                let _ = windows::Win32::Foundation::FreeLibrary(hmod);
                return None;
            };
            let func = std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                ActivateAudioInterfaceAsyncFn,
            >(proc);
            Some(LoadedActivateFn { hmod, func })
        }
    }

    fn activate_process_loopback(
        activate_fn: ActivateAudioInterfaceAsyncFn,
        pid: u32,
    ) -> Option<IAudioClient> {
        unsafe {
            let mut params = AudioClientActivationParams {
                activation_type: 1, // AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK
                process_loopback_params: AudioClientProcessLoopbackParams {
                    target_process_id: pid,
                    process_loopback_mode: 0, // INCLUDE_TARGET_PROCESS_TREE
                },
            };
            let variant = BlobPropVariant {
                vt: 65, // VT_BLOB
                res1: 0,
                res2: 0,
                res3: 0,
                cb_size: std::mem::size_of::<AudioClientActivationParams>() as u32,
                #[cfg(target_pointer_width = "64")]
                _pad: 0,
                p_blob_data: (&mut params as *mut AudioClientActivationParams).cast(),
            };
            let state = Arc::new((
                Mutex::new(CompletionState {
                    done: false,
                    hr: HRESULT(-1),
                    client: None,
                }),
                Condvar::new(),
            ));
            let handler = Box::into_raw(Box::new(ActivationHandler {
                vtbl: &HANDLER_VTBL,
                ref_count: std::sync::atomic::AtomicU32::new(1),
                state: Arc::clone(&state),
            }));
            let mut op_ptr: *mut c_void = std::ptr::null_mut();
            let hr = activate_fn(
                w!("VAD\\Process_Loopback"),
                &IID_IAUDIOCLIENT,
                &variant,
                handler.cast(),
                &mut op_ptr,
            );
            // 释放本地持有的一份引用（系统异步回调持有自己的引用）
            handler_release(handler.cast());
            if hr.is_err() {
                return None;
            }
            let (lock, cv) = &*state;
            let mut st = lock.lock().ok()?;
            let deadline = Instant::now() + Duration::from_secs(2);
            while !st.done {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    break;
                }
                let (next, res) = cv.wait_timeout(st, rem).ok()?;
                st = next;
                if res.timed_out() {
                    break;
                }
            }
            let client = if st.done && st.hr.is_ok() {
                st.client.take().map(|c| c.0)
            } else {
                None
            };
            if !op_ptr.is_null() {
                let vtbl = (*(op_ptr as *const ComObj)).vtbl;
                let rel: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*vtbl.add(2));
                let _ = rel(op_ptr);
            }
            client
        }
    }

    fn resolve_pid_for_source(source: &str) -> Option<u32> {
        let low = source.trim().to_ascii_lowercase();
        if low.is_empty() {
            return None;
        }
        let target_exe = if low.contains("cloudmusic") || low.contains("netease") {
            "cloudmusic.exe"
        } else if low.contains("qqmusic") {
            "qqmusic.exe"
        } else if low.contains("kugou") {
            "kugou.exe"
        } else if low.contains("kwmusic") {
            "kwmusic.exe"
        } else if low.contains("spotify") {
            "spotify.exe"
        } else if low.contains("sodamusic") || low.contains("汽水") {
            "sodamusic.exe"
        } else if low.contains("bodian") {
            "bodian_pc.exe"
        } else if low.contains("applemusic") {
            "applemusic.exe"
        } else if low.contains("chrome") {
            "chrome.exe"
        } else if low.contains("msedge") || low.contains("edge") {
            "msedge.exe"
        } else if low.contains("firefox") {
            "firefox.exe"
        } else if low.ends_with(".exe") {
            low.rsplit(['\\', '/']).next().unwrap_or(&low)
        } else {
            return None;
        };

        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut found = None;
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if name.eq_ignore_ascii_case(target_exe) {
                        found = Some(entry.th32ProcessID);
                        break;
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
            found
        }
    }

    pub(super) fn run_spectrum_worker(shared: Arc<SpectrumShared>) {
        let Some(loaded) = load_activate_fn() else {
            return;
        };
        let activate_fn = loaded.func;
        unsafe {
            let com_inited = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let mut fail_until: Option<Instant> = None;

            loop {
                if shared.stop.load(Ordering::Acquire) {
                    break;
                }
                if !shared.want_active.load(Ordering::Relaxed) {
                    if let Ok(mut l) = shared.latest.lock() {
                        *l = None;
                    }
                    std::thread::sleep(Duration::from_millis(160));
                    continue;
                }
                if fail_until.is_some_and(|t| Instant::now() < t) {
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
                let src = shared
                    .desired_source
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let Some(pid) = resolve_pid_for_source(&src) else {
                    std::thread::sleep(Duration::from_millis(450));
                    continue;
                };
                let Some(client) = activate_process_loopback(activate_fn, pid) else {
                    // 旧版系统或目标不支持进程环回：退避 30 秒，零 CPU 浪费
                    fail_until = Some(Instant::now() + Duration::from_secs(30));
                    continue;
                };

                let fmt = WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_PCM as u16,
                    nChannels: CHANNELS,
                    nSamplesPerSec: SAMPLE_RATE,
                    nAvgBytesPerSec: SAMPLE_RATE * u32::from(CHANNELS) * 2,
                    nBlockAlign: CHANNELS * 2,
                    wBitsPerSample: 16,
                    cbSize: 0,
                };
                let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
                    | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM;
                if client
                    .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &fmt, None)
                    .is_err()
                {
                    fail_until = Some(Instant::now() + Duration::from_secs(30));
                    continue;
                }
                let Ok(event) = CreateEventW(None, false, false, None) else {
                    fail_until = Some(Instant::now() + Duration::from_secs(10));
                    continue;
                };
                if client.SetEventHandle(event).is_err() {
                    let _ = CloseHandle(event);
                    fail_until = Some(Instant::now() + Duration::from_secs(10));
                    continue;
                }
                let Ok(capture) = client.GetService::<IAudioCaptureClient>() else {
                    let _ = CloseHandle(event);
                    fail_until = Some(Instant::now() + Duration::from_secs(10));
                    continue;
                };
                if client.Start().is_err() {
                    let _ = CloseHandle(event);
                    fail_until = Some(Instant::now() + Duration::from_secs(10));
                    continue;
                }

                let mut eq = EqualizerAnalyzer::new(SAMPLE_RATE);
                let mut fbuf: Vec<f32> = Vec::with_capacity(4096);
                let mut last_analyze = Instant::now() - Duration::from_millis(40);
                let mut last_src_check = Instant::now();

                loop {
                    if shared.stop.load(Ordering::Acquire)
                        || !shared.want_active.load(Ordering::Relaxed)
                    {
                        break;
                    }
                    if last_src_check.elapsed() >= Duration::from_millis(500) {
                        last_src_check = Instant::now();
                        let cur_src = shared
                            .desired_source
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        if cur_src != src {
                            break;
                        }
                    }
                    let wait = WaitForSingleObject(event, 40);
                    if wait == WAIT_OBJECT_0 {
                        let mut stream_ok = true;
                        loop {
                            let Ok(packet_frames) = capture.GetNextPacketSize() else {
                                stream_ok = false;
                                break;
                            };
                            if packet_frames == 0 {
                                break;
                            }
                            let mut data_ptr = std::ptr::null_mut::<u8>();
                            let mut num_frames = 0u32;
                            let mut buf_flags = 0u32;
                            if capture
                                .GetBuffer(&mut data_ptr, &mut num_frames, &mut buf_flags, None, None)
                                .is_err()
                            {
                                stream_ok = false;
                                break;
                            }
                            if num_frames == 0 {
                                break;
                            }
                            let total_samples = (num_frames as usize) * usize::from(CHANNELS);
                            fbuf.clear();
                            fbuf.resize(total_samples, 0.0);
                            if (buf_flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) == 0
                                && !data_ptr.is_null()
                            {
                                let pcm = std::slice::from_raw_parts(
                                    data_ptr as *const i16,
                                    total_samples,
                                );
                                for (dst, &s) in fbuf.iter_mut().zip(pcm.iter()) {
                                    *dst = f32::from(s) / 32768.0;
                                }
                            }
                            let _ = capture.ReleaseBuffer(num_frames);
                            eq.push_interleaved(&fbuf, usize::from(CHANNELS));
                        }
                        if !stream_ok {
                            break;
                        }
                    }
                    if last_analyze.elapsed() >= Duration::from_millis(28) {
                        last_analyze = Instant::now();
                        let bands = eq.analyze();
                        if let Ok(mut l) = shared.latest.lock() {
                            *l = Some((Instant::now(), bands));
                        }
                    }
                }

                let _ = client.Stop();
                let _ = CloseHandle(event);
            }
            if com_inited {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_analyzer_separates_low_and_high_pure_tones() {
        let sr = 44_100u32;
        let mut low_eq = EqualizerAnalyzer::new(sr);
        let mut high_eq = EqualizerAnalyzer::new(sr);
        let mut low_pcm = Vec::with_capacity(FFT_SIZE * 2);
        let mut high_pcm = Vec::with_capacity(FFT_SIZE * 2);
        for i in 0..FFT_SIZE {
            let t = i as f32 / sr as f32;
            let lo = (2.0 * PI * 180.0 * t).sin() * 0.8;
            let hi = (2.0 * PI * 4800.0 * t).sin() * 0.8;
            low_pcm.extend_from_slice(&[lo, lo]);
            high_pcm.extend_from_slice(&[hi, hi]);
        }
        low_eq.push_interleaved(&low_pcm, 2);
        high_eq.push_interleaved(&high_pcm, 2);
        let low_bands = low_eq.analyze();
        let high_bands = high_eq.analyze();

        let low_peak = low_bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        let high_peak = high_bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert!(low_peak < 6, "180Hz tone should peak in bass bands, got {low_peak}");
        assert!(high_peak >= 10, "4800Hz tone should peak in treble bands, got {high_peak}");
    }
}
