#[cfg(not(windows))]
mod stub {
    use super::super::model::{
        ExtendedSystemObservation, SystemEnvSnapshot, SystemObservation, SystemWatchConfig,
    };

    pub(crate) struct SystemStatusObserver;

    impl SystemStatusObserver {
        pub fn start(_: impl Fn() + Send + 'static) -> Self {
            Self
        }
        #[allow(dead_code)]
        pub fn set_enabled(&mut self, _: bool) {}
        #[allow(dead_code)]
        pub fn set_features(&mut self, _: bool, _: bool, _: bool) {}
        pub fn set_watch_config(&mut self, _: SystemWatchConfig) {}
        pub fn snapshot(&self) -> Option<SystemObservation> {
            None
        }
        #[allow(dead_code)]
        pub fn extended_snapshot(&self) -> Option<ExtendedSystemObservation> {
            None
        }
        pub fn env_snapshot(&self) -> SystemEnvSnapshot {
            SystemEnvSnapshot::default()
        }
    }
}

#[cfg(not(windows))]
pub(crate) use stub::SystemStatusObserver;

#[cfg(windows)]
mod windows_worker {
    use super::super::model::{
        watcher_retry_delay, ExtendedSystemObservation, ImeMode, NetworkState, PowerSnapshot,
        PrivacyUsage, SystemEnvSnapshot, SystemObservation, SystemStatus, SystemWatchConfig,
        UsbDriveEvent,
    };
    use super::super::win_env_audio::{
        drain_window_events, has_pending_window_events, pump_thread_messages, read_drive_type,
        read_network_state, read_power_snapshot, read_volume_label, AudioReader,
        DeviceAndPowerWindow, NetworkWatcher, DRIVE_FIXED, DRIVE_REMOVABLE,
    };
    use super::super::win_hooks_ime::{
        read_foreground_ime_mode, reset_ime_tracker, sync_caps_baseline, ComApartment,
        KeyboardHook, WinEvent, CAPS_ON, CAPS_WATCHING, IME_HOTKEY_COUNTER, IME_WATCHING, NUM_ON,
    };
    use super::super::win_privacy_reg::PrivacyWatcher;
    use std::sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, Mutex,
    };
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::INFINITE;
    use windows::Win32::UI::WindowsAndMessaging::{MsgWaitForMultipleObjects, QS_ALLINPUT};

    const IME_HOTKEY_FOLLOWUP_DELAY: Duration = Duration::from_millis(45);
    const IME_HOTKEY_RECHECK_DELAY: Duration = Duration::from_millis(75);
    const POLL_INTERVAL_MS: u32 = 240;
    const PRIVACY_HEARTBEAT_MS: u32 = 1_000;
    const NET_DEBOUNCE_DELAY: Duration = Duration::from_millis(350);
    const POWER_HEARTBEAT_SECS: u64 = 15;
    const MAX_USB_EVENT_RING: usize = 16;

    const FLAG_SYSTEM_ALERTS: u8 = 1 << 0;
    const FLAG_IME: u8 = 1 << 1;
    const FLAG_PRIVACY: u8 = 1 << 2;
    const FLAG_AUDIO_OUTPUT: u8 = 1 << 3;
    const FLAG_NETWORK: u8 = 1 << 4;
    const FLAG_POWER: u8 = 1 << 5;
    const FLAG_USB: u8 = 1 << 6;

    enum WorkerApartment {
        Mta(pawkit_core::runtime::Mta),
        Com(ComApartment),
    }

    impl WorkerApartment {
        fn enter() -> Option<Self> {
            pawkit_core::runtime::Mta::enter()
                .ok()
                .map(Self::Mta)
                .or_else(|| ComApartment::open().map(Self::Com))
        }
    }

    pub(crate) struct SystemStatusObserver {
        latest: Arc<Mutex<Option<SystemObservation>>>,
        extended: Arc<Mutex<Option<ExtendedSystemObservation>>>,
        env: Arc<Mutex<SystemEnvSnapshot>>,
        features: Arc<AtomicU8>,
        network_retry_reset: Arc<AtomicBool>,
        dev_win_retry_reset: Arc<AtomicBool>,
        keyboard_hook: Option<KeyboardHook>,
        worker: Option<JoinHandle<()>>,
        stop_event: Option<Arc<WinEvent>>,
        wake_event: Option<Arc<WinEvent>>,
    }

    impl SystemStatusObserver {
        pub fn start(on_change: impl Fn() + Send + 'static) -> Self {
            let latest = Arc::new(Mutex::new(None::<SystemObservation>));
            let extended = Arc::new(Mutex::new(None::<ExtendedSystemObservation>));
            let env = Arc::new(Mutex::new(SystemEnvSnapshot::default()));
            let features = Arc::new(AtomicU8::new(0));
            let network_retry_reset = Arc::new(AtomicBool::new(false));
            let dev_win_retry_reset = Arc::new(AtomicBool::new(false));
            let Some(stop_event) = WinEvent::new(true).map(Arc::new) else {
                return Self {
                    latest,
                    extended,
                    env,
                    features,
                    network_retry_reset,
                    dev_win_retry_reset,
                    keyboard_hook: None,
                    worker: None,
                    stop_event: None,
                    wake_event: None,
                };
            };
            let Some(wake_event) = WinEvent::new(false).map(Arc::new) else {
                return Self {
                    latest,
                    extended,
                    env,
                    features,
                    network_retry_reset,
                    dev_win_retry_reset,
                    keyboard_hook: None,
                    worker: None,
                    stop_event: Some(stop_event),
                    wake_event: None,
                };
            };

            let legacy_out = latest.clone();
            let ext_out = extended.clone();
            let env_out = env.clone();
            let feature_flags = features.clone();
            let network_retry_reset_wait = network_retry_reset.clone();
            let dev_win_retry_reset_wait = dev_win_retry_reset.clone();
            let stop_wait = stop_event.clone();
            let wake_wait = wake_event.clone();

            let worker = thread::Builder::new()
                .name("pawkit-system-status".into())
                .spawn(move || {
                    let apartment = WorkerApartment::enter();
                    let mut audio = AudioReader::default();
                    let mut published_audio: Option<super::super::model::AudioOutput> = None;
                    let mut pending_audio_endpoint: Option<String> = None;
                    let mut audio_none_streak: u8 = 0;
                    let mut generation = 0_u64;
                    let mut last_reliable = None::<Instant>;

                    let mut ext_generation = 0_u64;
                    let mut last_ext_reliable = None::<Instant>;
                    let mut privacy_watcher: Option<PrivacyWatcher> = None;
                    let mut cached_privacy = PrivacyUsage::default();
                    let mut cached_ime_mode: Option<ImeMode> = None;
                    let mut ime_was_enabled = false;
                    let mut seen_ime_hotkey = IME_HOTKEY_COUNTER.load(Ordering::Acquire);
                    let mut published_ime_hotkey = seen_ime_hotkey;
                    let mut ime_followup_due: Option<Instant> = None;
                    let mut ime_recheck_due: Option<Instant> = None;
                    let mut pre_hotkey_ime: Option<ImeMode> = None;
                    let mut last_ime_poll: Option<Instant> = None;
                    let mut last_legacy_poll: Option<Instant> = None;

                    let mut network_watcher: Option<NetworkWatcher> = None;
                    let mut network_retry_failures = 0_u32;
                    let mut next_network_retry: Option<Instant> = None;
                    let net_dirty = Arc::new(AtomicBool::new(false));
                    let mut net_debounce_due: Option<Instant> = None;
                    let mut cached_network: Option<NetworkState> = None;

                    let mut event_window: Option<DeviceAndPowerWindow> = None;
                    let mut dev_win_retry_failures = 0_u32;
                    let mut next_dev_win_retry: Option<Instant> = None;
                    let mut cached_power: Option<PowerSnapshot> = None;
                    let mut last_power_poll: Option<Instant> = None;
                    let mut usb_seq = 0_u64;
                    let mut cached_usb_events: Vec<UsbDriveEvent> = Vec::new();

                    loop {
                        if stop_wait.is_signaled() {
                            break;
                        }
                        pump_thread_messages();

                        let flags = feature_flags.load(Ordering::Acquire);
                        let guard_tripped = crate::shell::resources::GUARD.tripped();
                        let want_caps_num = (flags & FLAG_SYSTEM_ALERTS) != 0 && !guard_tripped;
                        let want_audio = (flags & (FLAG_SYSTEM_ALERTS | FLAG_AUDIO_OUTPUT)) != 0
                            && !guard_tripped;
                        let want_ime = (flags & FLAG_IME) != 0 && !guard_tripped;
                        let want_privacy = (flags & FLAG_PRIVACY) != 0 && !guard_tripped;
                        let want_network = (flags & FLAG_NETWORK) != 0 && !guard_tripped;
                        let want_power = (flags & FLAG_POWER) != 0 && !guard_tripped;
                        let want_usb = (flags & FLAG_USB) != 0 && !guard_tripped;
                        let now = Instant::now();
                        let mut notify_ui = false;

                        if want_audio {
                            let legacy_due = last_legacy_poll.is_none_or(|prev| {
                                now.saturating_duration_since(prev)
                                    >= Duration::from_millis(u64::from(POLL_INTERVAL_MS))
                            });
                            let lock_watching =
                                want_caps_num && CAPS_WATCHING.load(Ordering::Acquire);
                            let caps_now = lock_watching.then(|| CAPS_ON.load(Ordering::Relaxed));
                            let num_now = lock_watching.then(|| NUM_ON.load(Ordering::Relaxed));
                            let lock_changed = legacy_out
                                .lock()
                                .ok()
                                .and_then(|v| {
                                    v.as_ref()
                                        .map(|o| (o.status.caps_lock, o.status.num_lock))
                                })
                                != Some((caps_now, num_now));

                            if legacy_due || lock_changed {
                                let raw_output = apartment.as_ref().and_then(|_| audio.read());
                                let stabilized_output = match raw_output {
                                    Some(next) => {
                                        audio_none_streak = 0;
                                        match published_audio.as_ref() {
                                            None => {
                                                pending_audio_endpoint = None;
                                                published_audio = Some(next.clone());
                                                Some(next)
                                            }
                                            Some(cur) if cur.endpoint == next.endpoint => {
                                                // 同一端点音量/静音变化立即透传
                                                pending_audio_endpoint = None;
                                                published_audio = Some(next.clone());
                                                Some(next)
                                            }
                                            Some(_) => {
                                                // 端点 GUID 变化需连续两次轮询（~240ms）确认，过滤蓝牙音频单帧瞬态抖动
                                                if pending_audio_endpoint.as_deref()
                                                    == Some(next.endpoint.as_str())
                                                {
                                                    pending_audio_endpoint = None;
                                                    published_audio = Some(next.clone());
                                                    Some(next)
                                                } else {
                                                    pending_audio_endpoint =
                                                        Some(next.endpoint.clone());
                                                    published_audio.clone()
                                                }
                                            }
                                        }
                                    }
                                    None => {
                                        pending_audio_endpoint = None;
                                        audio_none_streak = audio_none_streak.saturating_add(1);
                                        if audio_none_streak >= 3 {
                                            published_audio = None;
                                        }
                                        published_audio.clone()
                                    }
                                };
                                let status = SystemStatus {
                                    output: stabilized_output,
                                    caps_lock: caps_now,
                                    num_lock: num_now,
                                };
                                let sampled_at = Instant::now();
                                if last_reliable.is_none_or(|previous| {
                                    sampled_at.saturating_duration_since(previous)
                                        > Duration::from_secs(2)
                                }) {
                                    generation = generation.wrapping_add(1);
                                }
                                last_reliable = Some(sampled_at);
                                last_legacy_poll = Some(sampled_at);
                                let changed = legacy_out
                                    .lock()
                                    .map(|mut value| {
                                        let changed = value.as_ref().is_none_or(|previous| {
                                            previous.status != status
                                                || previous.generation != generation
                                        });
                                        *value = Some(SystemObservation {
                                            status,
                                            sampled_at,
                                            generation,
                                        });
                                        changed
                                    })
                                    .unwrap_or(false);
                                notify_ui |= changed;
                            }
                        } else {
                            last_reliable = None;
                            last_legacy_poll = None;
                            audio = AudioReader::default();
                            published_audio = None;
                            pending_audio_endpoint = None;
                            audio_none_streak = 0;
                            if let Ok(mut value) = legacy_out.lock() {
                                *value = None;
                            }
                        }

                        if want_ime || want_privacy {
                            if want_privacy {
                                if privacy_watcher.is_none() {
                                    let mut watcher = PrivacyWatcher::open();
                                    cached_privacy = watcher.read_all();
                                    privacy_watcher = Some(watcher);
                                } else if let Some(watcher) = privacy_watcher.as_mut() {
                                    watcher.refresh_signaled(&mut cached_privacy);
                                }
                            } else {
                                privacy_watcher = None;
                                cached_privacy = PrivacyUsage::default();
                            }

                            if want_ime {
                                if !ime_was_enabled {
                                    ime_was_enabled = true;
                                    seen_ime_hotkey = IME_HOTKEY_COUNTER.load(Ordering::Acquire);
                                    published_ime_hotkey = seen_ime_hotkey;
                                    ime_followup_due = None;
                                    ime_recheck_due = None;
                                    cached_ime_mode = read_foreground_ime_mode();
                                    last_ime_poll = Some(now);
                                } else {
                                    let raw_hotkey = IME_HOTKEY_COUNTER.load(Ordering::Acquire);
                                    if raw_hotkey != seen_ime_hotkey {
                                        seen_ime_hotkey = raw_hotkey;
                                        pre_hotkey_ime = cached_ime_mode;
                                        ime_followup_due = Some(now + IME_HOTKEY_FOLLOWUP_DELAY);
                                        ime_recheck_due = None;
                                    }

                                    if ime_followup_due.is_some_and(|due| now >= due) {
                                        ime_followup_due = None;
                                        cached_ime_mode = read_foreground_ime_mode();
                                        last_ime_poll = Some(now);
                                        if cached_ime_mode == pre_hotkey_ime {
                                            ime_recheck_due = Some(now + IME_HOTKEY_RECHECK_DELAY);
                                        } else {
                                            published_ime_hotkey = seen_ime_hotkey;
                                        }
                                    } else if ime_recheck_due.is_some_and(|due| now >= due) {
                                        ime_recheck_due = None;
                                        cached_ime_mode = read_foreground_ime_mode();
                                        published_ime_hotkey = seen_ime_hotkey;
                                        last_ime_poll = Some(now);
                                    } else if ime_followup_due.is_none()
                                        && last_ime_poll.is_none_or(|prev| {
                                            now.saturating_duration_since(prev)
                                                >= Duration::from_millis(u64::from(
                                                    POLL_INTERVAL_MS,
                                                ))
                                        })
                                    {
                                        cached_ime_mode = read_foreground_ime_mode();
                                        last_ime_poll = Some(now);
                                    }
                                }
                            } else {
                                ime_was_enabled = false;
                                cached_ime_mode = None;
                                ime_followup_due = None;
                                ime_recheck_due = None;
                                last_ime_poll = None;
                            }

                            let sampled_at = Instant::now();
                            if last_ext_reliable.is_none_or(|previous| {
                                sampled_at.saturating_duration_since(previous)
                                    > Duration::from_secs(3)
                            }) {
                                ext_generation = ext_generation.wrapping_add(1);
                            }
                            last_ext_reliable = Some(sampled_at);
                            let next_ext = ExtendedSystemObservation {
                                ime_mode: cached_ime_mode,
                                ime_hotkey_triggered: published_ime_hotkey,
                                privacy: cached_privacy.clone(),
                                sampled_at,
                                generation: ext_generation,
                            };
                            let changed = ext_out
                                .lock()
                                .map(|mut value| {
                                    let changed = value.as_ref().is_none_or(|previous| {
                                        previous.ime_mode != next_ext.ime_mode
                                            || previous.ime_hotkey_triggered
                                                != next_ext.ime_hotkey_triggered
                                            || previous.privacy != next_ext.privacy
                                            || previous.generation != next_ext.generation
                                    });
                                    *value = Some(next_ext);
                                    changed
                                })
                                .unwrap_or(false);
                            notify_ui |= changed;
                        } else {
                            last_ext_reliable = None;
                            privacy_watcher = None;
                            cached_privacy = PrivacyUsage::default();
                            cached_ime_mode = None;
                            ime_was_enabled = false;
                            ime_followup_due = None;
                            ime_recheck_due = None;
                            last_ime_poll = None;
                            if let Ok(mut value) = ext_out.lock() {
                                *value = None;
                            }
                        }

                        // 事件驱动网络状态观察（350ms 去抖合并 DHCP / 网卡切换抖动；注册失败按 5s->15s->60s 退避）
                        if want_network {
                            if network_retry_reset_wait.swap(false, Ordering::AcqRel) {
                                network_retry_failures = 0;
                                next_network_retry = None;
                            }
                            if network_watcher.is_none()
                                && next_network_retry.is_none_or(|due| now >= due)
                            {
                                network_watcher = NetworkWatcher::register(
                                    wake_wait.clone(),
                                    net_dirty.clone(),
                                );
                                cached_network = Some(read_network_state());
                                if network_watcher.is_some() {
                                    network_retry_failures = 0;
                                    next_network_retry = None;
                                } else {
                                    network_retry_failures =
                                        network_retry_failures.saturating_add(1);
                                    next_network_retry =
                                        Some(now + watcher_retry_delay(network_retry_failures));
                                }
                            }
                            if net_dirty.swap(false, Ordering::AcqRel) {
                                net_debounce_due = Some(now + NET_DEBOUNCE_DELAY);
                            }
                            if net_debounce_due.is_some_and(|due| now >= due) {
                                net_debounce_due = None;
                                cached_network = Some(read_network_state());
                            }
                        } else {
                            network_watcher = None;
                            network_retry_failures = 0;
                            next_network_retry = None;
                            network_retry_reset_wait.store(false, Ordering::Release);
                            net_dirty.store(false, Ordering::Release);
                            net_debounce_due = None;
                            cached_network = None;
                        }

                        // 事件驱动隐藏窗口：监听本机电源状态广播与 USB 可移动磁盘插拔广播（创建失败按 5s->15s->60s 退避）
                        if want_power || want_usb {
                            if dev_win_retry_reset_wait.swap(false, Ordering::AcqRel) {
                                dev_win_retry_failures = 0;
                                next_dev_win_retry = None;
                            }
                            if let Some(win) = event_window.as_mut() {
                                win.set_power_notifications(want_power);
                            } else if next_dev_win_retry.is_none_or(|due| now >= due) {
                                event_window = DeviceAndPowerWindow::create(want_power);
                                if event_window.is_some() {
                                    dev_win_retry_failures = 0;
                                    next_dev_win_retry = None;
                                } else {
                                    dev_win_retry_failures =
                                        dev_win_retry_failures.saturating_add(1);
                                    next_dev_win_retry =
                                        Some(now + watcher_retry_delay(dev_win_retry_failures));
                                }
                            }
                        } else {
                            event_window = None;
                            dev_win_retry_failures = 0;
                            next_dev_win_retry = None;
                            dev_win_retry_reset_wait.store(false, Ordering::Release);
                        }

                        let (power_event_fired, usb_raw_events) = drain_window_events();
                        if want_power {
                            let heartbeat_due = last_power_poll.is_none_or(|prev| {
                                now.saturating_duration_since(prev)
                                    >= Duration::from_secs(POWER_HEARTBEAT_SECS)
                            });
                            if power_event_fired || heartbeat_due || cached_power.is_none() {
                                cached_power = read_power_snapshot();
                                last_power_poll = Some(now);
                            }
                        } else {
                            cached_power = None;
                            last_power_poll = None;
                        }

                        if want_usb {
                            for (arrived, drive) in usb_raw_events {
                                if arrived {
                                    let dt = read_drive_type(&drive);
                                    if dt != DRIVE_REMOVABLE && dt != DRIVE_FIXED {
                                        continue;
                                    }
                                    let label = read_volume_label(&drive);
                                    usb_seq = usb_seq.wrapping_add(1).max(1);
                                    cached_usb_events.push(UsbDriveEvent {
                                        seq: usb_seq,
                                        arrived: true,
                                        drive,
                                        label,
                                    });
                                } else {
                                    usb_seq = usb_seq.wrapping_add(1).max(1);
                                    cached_usb_events.push(UsbDriveEvent {
                                        seq: usb_seq,
                                        arrived: false,
                                        drive,
                                        label: String::new(),
                                    });
                                }
                            }
                            if cached_usb_events.len() > MAX_USB_EVENT_RING {
                                let excess = cached_usb_events.len() - MAX_USB_EVENT_RING;
                                cached_usb_events.drain(0..excess);
                            }
                        } else {
                            cached_usb_events.clear();
                        }

                        let next_env = SystemEnvSnapshot {
                            network: cached_network.clone(),
                            power: cached_power,
                            usb_events: cached_usb_events.clone(),
                        };
                        let env_changed = env_out
                            .lock()
                            .map(|mut value| {
                                if *value != next_env {
                                    *value = next_env;
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        notify_ui |= env_changed;

                        if notify_ui {
                            on_change();
                        }

                        pump_thread_messages();
                        if has_pending_window_events() || net_dirty.load(Ordering::Acquire) {
                            continue;
                        }

                        let timeout_ms = if flags == 0 {
                            INFINITE
                        } else if guard_tripped {
                            500
                        } else {
                            let mut wait_ms = INFINITE;
                            if want_audio || want_ime {
                                wait_ms = wait_ms.min(POLL_INTERVAL_MS);
                            } else if want_privacy {
                                wait_ms = wait_ms.min(PRIVACY_HEARTBEAT_MS);
                            }
                            if want_power {
                                let power_due = last_power_poll.map_or(now, |prev| {
                                    prev + Duration::from_secs(POWER_HEARTBEAT_SECS)
                                });
                                let rem = power_due
                                    .saturating_duration_since(Instant::now())
                                    .as_millis();
                                wait_ms = wait_ms.min(u32::try_from(rem).unwrap_or(u32::MAX));
                            }
                            let now = Instant::now();
                            for due in [
                                ime_followup_due,
                                ime_recheck_due,
                                net_debounce_due,
                                next_network_retry,
                                next_dev_win_retry,
                            ]
                            .into_iter()
                            .flatten()
                            {
                                let rem = due.saturating_duration_since(now).as_millis();
                                wait_ms = wait_ms.min(u32::try_from(rem).unwrap_or(u32::MAX));
                            }
                            wait_ms
                        };

                        let mut handles = [HANDLE::default(); 4];
                        let mut count = 0_usize;
                        handles[count] = stop_wait.handle();
                        count += 1;
                        handles[count] = wake_wait.handle();
                        count += 1;
                        if let Some(watcher) = privacy_watcher.as_ref() {
                            if let Some(h) = watcher.mic.wait_handle() {
                                handles[count] = h;
                                count += 1;
                            }
                            if let Some(h) = watcher.cam.wait_handle() {
                                handles[count] = h;
                                count += 1;
                            }
                        }

                        let wait_res = unsafe {
                            MsgWaitForMultipleObjects(
                                Some(&handles[..count]),
                                false,
                                timeout_ms,
                                QS_ALLINPUT,
                            )
                        };
                        if wait_res == WAIT_OBJECT_0 {
                            break;
                        }
                    }

                    drop(network_watcher);
                    drop(event_window);
                    drop(privacy_watcher);
                    drop(audio);
                    drop(apartment);
                })
                .ok();

            Self {
                latest,
                extended,
                env,
                features,
                network_retry_reset,
                dev_win_retry_reset,
                keyboard_hook: None,
                worker,
                stop_event: Some(stop_event),
                wake_event: Some(wake_event),
            }
        }

        #[allow(dead_code)]
        pub fn set_enabled(&mut self, enabled: bool) {
            self.set_features(enabled, false, false);
        }

        #[allow(dead_code)]
        pub fn set_features(&mut self, system_alerts: bool, ime: bool, privacy: bool) {
            self.set_watch_config(SystemWatchConfig {
                system_status: system_alerts,
                ime,
                privacy,
                ..SystemWatchConfig::default()
            });
        }

        pub fn set_watch_config(&mut self, cfg: SystemWatchConfig) {
            let next = (u8::from(cfg.system_status) * FLAG_SYSTEM_ALERTS)
                | (u8::from(cfg.ime) * FLAG_IME)
                | (u8::from(cfg.privacy) * FLAG_PRIVACY)
                | (u8::from(cfg.audio_output) * FLAG_AUDIO_OUTPUT)
                | (u8::from(cfg.network) * FLAG_NETWORK)
                | (u8::from(cfg.power) * FLAG_POWER)
                | (u8::from(cfg.usb) * FLAG_USB);
            let prev = self.features.swap(next, Ordering::AcqRel);
            if next == prev {
                return;
            }
            if cfg.network && (prev & FLAG_NETWORK) == 0 {
                self.network_retry_reset.store(true, Ordering::Release);
            }
            if (cfg.power || cfg.usb) && (prev & (FLAG_POWER | FLAG_USB)) == 0 {
                self.dev_win_retry_reset.store(true, Ordering::Release);
            }

            let need_hook = cfg.system_status || cfg.ime;
            if need_hook {
                if self.keyboard_hook.is_none() {
                    if let Some(wake) = self.wake_event.as_ref() {
                        self.keyboard_hook =
                            KeyboardHook::install(wake.handle(), cfg.system_status, cfg.ime);
                    }
                } else {
                    let prev_caps = (prev & FLAG_SYSTEM_ALERTS) != 0;
                    let prev_ime = (prev & FLAG_IME) != 0;
                    if cfg.system_status && !prev_caps {
                        sync_caps_baseline();
                    }
                    if cfg.ime && !prev_ime {
                        reset_ime_tracker();
                    }
                    CAPS_WATCHING.store(cfg.system_status, Ordering::Release);
                    IME_WATCHING.store(cfg.ime, Ordering::Release);
                }
            } else {
                self.keyboard_hook = None;
            }

            if !cfg.system_status && !cfg.audio_output {
                if let Ok(mut value) = self.latest.lock() {
                    *value = None;
                }
            }
            if !cfg.ime && !cfg.privacy {
                if let Ok(mut value) = self.extended.lock() {
                    *value = None;
                }
            }
            if let Some(wake) = self.wake_event.as_ref() {
                wake.signal();
            }
        }

        pub fn snapshot(&self) -> Option<SystemObservation> {
            let sample = self.latest.lock().ok()?.clone()?;
            (sample.sampled_at.elapsed() <= Duration::from_secs(2)).then_some(sample)
        }

        #[allow(dead_code)]
        pub fn extended_snapshot(&self) -> Option<ExtendedSystemObservation> {
            let sample = self.extended.lock().ok()?.clone()?;
            (sample.sampled_at.elapsed() <= Duration::from_secs(3)).then_some(sample)
        }

        pub fn env_snapshot(&self) -> SystemEnvSnapshot {
            self.env.lock().map(|g| g.clone()).unwrap_or_default()
        }
    }

    impl Drop for SystemStatusObserver {
        fn drop(&mut self) {
            self.keyboard_hook = None;
            if let Some(stop) = self.stop_event.as_ref() {
                stop.signal();
            }
            // 音频设备异常时不在界面线程等待 COM 返回。
            if let Some(worker) = self.worker.take().filter(JoinHandle::is_finished) {
                let _ = worker.join();
            }
        }
    }
}

#[cfg(windows)]
pub(crate) use windows_worker::SystemStatusObserver;
