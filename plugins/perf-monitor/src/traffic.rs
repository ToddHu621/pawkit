//! Windows 原生累计网络流量统计（基于 WinRT `NetworkInformation`，与 Windows「数据使用量」同源）：
//! - 仅汇总 Wi-Fi / 有线以太网（`IanaInterfaceType == 6`）/ 移动网络，过滤 VPN 等虚拟通道，避免重复计费；
//! - 包含小兜未运行期间的流量，重启不清零；
//! - 异步非阻塞执行并带超时取消保护（独立 MTA 线程），绝不阻塞 CPU / 内存 / GPU / 进程主采样环；
//! - 最多每 30 秒按需刷新一次，仅在性能面板展开时触发。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const REFRESH_INTERVAL: Duration = Duration::from_secs(30);
#[cfg(windows)]
const PER_PROFILE_TIMEOUT: Duration = Duration::from_millis(2500);
#[cfg(windows)]
const TOTAL_QUERY_TIMEOUT: Duration = Duration::from_millis(4000);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrafficTotals {
    pub period_days: u8,
    pub down_bytes: u64,
    pub up_bytes: u64,
}

#[derive(Default)]
struct TrafficSharedState {
    cached: Option<TrafficTotals>,
    last_period: Option<u8>,
    last_refresh: Option<Instant>,
    in_flight: bool,
}

pub(crate) struct TrafficTracker {
    shared: Arc<Mutex<TrafficSharedState>>,
}

impl Default for TrafficTracker {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(TrafficSharedState::default())),
        }
    }
}

impl TrafficTracker {
    pub fn reset(&mut self) {
        if let Ok(mut g) = self.shared.lock() {
            g.last_refresh = None;
        }
    }

    /// 非阻塞返回当前周期的累计流量缓存，必要时在独立后台 MTA 线程异步刷新。
    pub fn sample(
        &mut self,
        period_days: u8,
        on_ready: &Arc<dyn Fn() + Send + Sync>,
    ) -> Option<TrafficTotals> {
        let now = Instant::now();
        let (cached, should_spawn) = {
            let Ok(mut g) = self.shared.lock() else {
                return None;
            };
            let fresh = g.last_period == Some(period_days)
                && g.last_refresh
                    .is_some_and(|t| now.saturating_duration_since(t) < REFRESH_INTERVAL);
            let matching_cache = g.cached.filter(|c| c.period_days == period_days);
            if fresh || g.in_flight {
                return matching_cache;
            }
            g.in_flight = true;
            g.last_period = Some(period_days);
            g.last_refresh = Some(now);
            (matching_cache, true)
        };

        if should_spawn {
            #[cfg(windows)]
            {
                let shared = Arc::clone(&self.shared);
                let notify = Arc::clone(on_ready);
                let spawn_res = std::thread::Builder::new()
                    .name("pawkit-perf-traffic".into())
                    .spawn(move || {
                        let totals = read_winrt_traffic(period_days);
                        if let Ok(mut g) = shared.lock() {
                            if let Some(t) = totals {
                                g.cached = Some(t);
                            }
                            g.last_refresh = Some(Instant::now());
                            g.in_flight = false;
                        }
                        if totals.is_some() {
                            notify();
                        }
                    });
                if spawn_res.is_err() {
                    if let Ok(mut g) = self.shared.lock() {
                        g.in_flight = false;
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let _ = on_ready;
                if let Ok(mut g) = self.shared.lock() {
                    g.in_flight = false;
                }
            }
        }

        cached
    }
}

#[cfg(windows)]
struct ComMtaGuard {
    should_uninit: bool,
    uninit_fn: Option<unsafe extern "system" fn()>,
    lib: Option<windows::Win32::Foundation::HMODULE>,
}

#[cfg(windows)]
impl ComMtaGuard {
    /// 动态调用 `ole32.dll!CoInitializeEx(NULL, COINIT_MULTITHREADED)`，确保 WinRT 异步接口在合法 MTA 线程内执行。
    fn enter() -> Self {
        use std::ffi::c_void;
        use windows::core::{PCSTR, PCWSTR};
        use windows::Win32::Foundation::FreeLibrary;
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

        type FnCoInitializeEx = unsafe extern "system" fn(*const c_void, u32) -> i32;
        type FnCoUninitialize = unsafe extern "system" fn();
        const COINIT_MULTITHREADED: u32 = 0x0;

        let ole32: Vec<u16> = "ole32.dll\0".encode_utf16().collect();
        unsafe {
            let Ok(lib) = LoadLibraryW(PCWSTR(ole32.as_ptr())) else {
                return Self {
                    should_uninit: false,
                    uninit_fn: None,
                    lib: None,
                };
            };
            let init_sym = GetProcAddress(lib, PCSTR(c"CoInitializeEx".as_ptr().cast()));
            let uninit_sym = GetProcAddress(lib, PCSTR(c"CoUninitialize".as_ptr().cast()));
            let Some(init_p) = init_sym else {
                let _ = FreeLibrary(lib);
                return Self {
                    should_uninit: false,
                    uninit_fn: None,
                    lib: None,
                };
            };
            let init_fn: FnCoInitializeEx = std::mem::transmute(init_p as *const ());
            let hr = init_fn(std::ptr::null(), COINIT_MULTITHREADED);
            // S_OK (0) / S_FALSE (1) 表示成功初始化并需配对 CoUninitialize；RPC_E_CHANGED_MODE 无需反初始化
            let should_uninit = hr == 0 || hr == 1;
            let uninit_fn: Option<FnCoUninitialize> =
                uninit_sym.map(|p| std::mem::transmute(p as *const ()));
            Self {
                should_uninit,
                uninit_fn,
                lib: Some(lib),
            }
        }
    }
}

#[cfg(windows)]
impl Drop for ComMtaGuard {
    fn drop(&mut self) {
        unsafe {
            if self.should_uninit {
                if let Some(f) = self.uninit_fn {
                    f();
                }
            }
            if let Some(lib) = self.lib {
                let _ = windows::Win32::Foundation::FreeLibrary(lib);
            }
        }
    }
}

#[cfg(windows)]
fn read_winrt_traffic(period_days: u8) -> Option<TrafficTotals> {
    use windows::Foundation::{AsyncStatus, DateTime};
    use windows::Networking::Connectivity::{
        DataUsageGranularity, NetworkInformation, NetworkUsageStates, TriStates,
    };

    let _com = ComMtaGuard::enter();

    // WinRT DateTime.UniversalTime 是自 1601-01-01T00:00:00Z 起的 100ns tick 数
    const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    let now_unix = crate::samplers::unix_now();
    let start_unix = if period_days == 0 {
        // 当天本地 0 点
        let now_local = pawkit_core::fs_util::local_midnight_unix(now_unix);
        now_local.min(now_unix)
    } else {
        now_unix.saturating_sub(i64::from(period_days) * 86_400)
    };
    let start_dt = DateTime {
        UniversalTime: start_unix.saturating_add(EPOCH_DIFF_SECS) * 10_000_000,
    };
    let end_dt = DateTime {
        UniversalTime: now_unix.saturating_add(EPOCH_DIFF_SECS) * 10_000_000,
    };

    let profiles = NetworkInformation::GetConnectionProfiles().ok()?;
    let states = NetworkUsageStates {
        Roaming: TriStates::DoNotCare,
        Shared: TriStates::DoNotCare,
    };
    let mut down = 0u64;
    let mut up = 0u64;
    let mut any = false;
    let total_deadline = Instant::now() + TOTAL_QUERY_TIMEOUT;

    for profile in profiles {
        if Instant::now() >= total_deadline {
            break;
        }
        if !counts_physical_profile(&profile) {
            continue;
        }
        let Ok(op) = profile.GetNetworkUsageAsync(
            start_dt,
            end_dt,
            DataUsageGranularity::Total,
            states,
        ) else {
            continue;
        };
        let op_deadline = (Instant::now() + PER_PROFILE_TIMEOUT).min(total_deadline);
        let mut completed = false;
        loop {
            match op.Status() {
                Ok(AsyncStatus::Completed) => {
                    completed = true;
                    break;
                }
                Ok(AsyncStatus::Started) => {
                    if Instant::now() >= op_deadline {
                        let _ = op.Cancel();
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                _ => break,
            }
        }
        if !completed {
            continue;
        }
        let Ok(list) = op.GetResults() else {
            continue;
        };
        for item in list {
            if let Ok(rx) = item.BytesReceived() {
                down = down.saturating_add(rx);
                any = true;
            }
            if let Ok(tx) = item.BytesSent() {
                up = up.saturating_add(tx);
                any = true;
            }
        }
    }

    any.then_some(TrafficTotals {
        period_days,
        down_bytes: down,
        up_bytes: up,
    })
}

#[cfg(windows)]
fn counts_physical_profile(profile: &windows::Networking::Connectivity::ConnectionProfile) -> bool {
    const IANA_ETHERNET: u32 = 6;
    if profile.IsWlanConnectionProfile().unwrap_or(false)
        || profile.IsWwanConnectionProfile().unwrap_or(false)
    {
        return true;
    }
    profile
        .NetworkAdapter()
        .and_then(|a| a.IanaInterfaceType())
        .is_ok_and(|t| t == IANA_ETHERNET)
}
