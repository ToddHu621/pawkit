//! 小兜「区域截图、桌面贴图、离线 OCR、原位屏幕翻译与双向长截图」一体化引擎。
//!
//! 关键工程保证：
//! - **零常驻开销**：平时不截图时 `0` 个遮罩 HWND、`0 KB` 屏幕底片内存；退出截图立即销毁释放；
//! - **原生热键首帧瞬时锁帧（内置预截图优化）**：专用轻量热键线程在收到 `WM_HOTKEY` 的同一毫秒直接抓取全虚拟桌面底片（`<8ms`，缓存 `2s`），彻底杜绝右键菜单或悬停气泡在窗口切换间隙消失；
//! - **单元测试零副作用**：`ScreenshotService::new_disabled()` 不注册系统全局热键、不拉起任何后台线程，仅在桌面宿主启动后按配置挂载热键监听。

pub mod annotations;
pub mod canvas;
pub mod capture;
pub mod clipboard_out;
pub mod hotkey;
pub mod long_capture;
pub mod ocr_win;
pub mod overlay_ui;
pub mod overlay_win;
pub mod pin_window;
#[cfg(test)]
mod tests;
pub mod toolbar_icons;
pub mod translate;

use crate::assist::ai_quota::AiQuotaConfig;
use capture::{capture_virtual_screen, VirtualScreenFrame};
use hotkey::{
    normalize_hotkey_or_default, parse_hotkey_spec, DEFAULT_SCREENSHOT_HOTKEY, HK_MOD_NOREPEAT,
};
use overlay_win::{run_overlay_session, OverlayLaunchParams};
pub use pin_window::{active_pin_count, close_all_pins, list_active_pins, unlock_and_flash_all_pins};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
pub use translate::TranslateTargetLang;

static SESSION_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// 预抓取首帧的有效期（对齐 ZTools `PRIMED_SCREENSHOT_TTL_MS = 2000`）。
const PRIMED_FRAME_TTL: Duration = Duration::from_millis(2000);

/// 持久化于 `settings.toolbox.screenshot` 的截图与贴图偏好配置。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenshotConfig {
    /// 是否启用全局截图快捷键（默认开启）。
    pub hotkey_enabled: bool,
    /// 全局截图快捷键组合（默认 `"Alt+S"`）。
    pub hotkey: String,
    /// 从面板或快捷键截图时是否自动临时避让小兜桌宠与顶部胶囊（默认关闭以保留截小兜自身的能力）。
    pub hide_pawkit_on_capture: bool,
    /// 完成复制截图时是否同时自动保存一份副本到本地目录。
    pub auto_save_enabled: bool,
    /// 自动保存目录（为空时默认存至 `%APPDATA%\Pawkit\screenshots`）。
    pub auto_save_dir: String,
    /// `文/A` 屏幕原位翻译的默认目标语言。
    pub translate_target_lang: TranslateTargetLang,
    /// 框选松手即复制，跳过编辑工具栏（默认关闭）。
    #[serde(default)]
    pub quick_copy_mode: bool,
    /// 启用直拉 CDN 离线英译中模型（默认关闭）。
    #[serde(default)]
    pub offline_translate_enabled: bool,
    /// 自定义离线模型目录，留空默认 `%LOCALAPPDATA%\Pawkit\models`。
    #[serde(default)]
    pub offline_model_dir: String,
}

impl Default for ScreenshotConfig {
    fn default() -> Self {
        Self {
            hotkey_enabled: true,
            hotkey: DEFAULT_SCREENSHOT_HOTKEY.to_string(),
            hide_pawkit_on_capture: false,
            auto_save_enabled: false,
            auto_save_dir: String::new(),
            translate_target_lang: TranslateTargetLang::ZhCn,
            quick_copy_mode: false,
            offline_translate_enabled: false,
            offline_model_dir: String::new(),
        }
    }
}

impl ScreenshotConfig {
    pub fn sanitize(&mut self) {
        self.hotkey = normalize_hotkey_or_default(&self.hotkey);
        self.auto_save_dir = self.auto_save_dir.trim().to_string();
        self.offline_model_dir = self.offline_model_dir.trim().to_string();
    }
}

/// 触发截图会话的入口模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreenshotTriggerMode {
    /// 标准交互式区域截图（悬停窗口吸附 + 8 控制点 + 18 键工具栏）。
    #[default]
    Region,
    /// 框选松手即复制，跳过编辑工具栏。
    RegionQuickCopy,
    /// 当前显示器全屏快截并立即写入剪贴板。
    FullScreen,
    /// 独立屏幕像素取色器（11×11 放大镜准星，点击或按 C 复制色值）。
    ColorPicker,
}

/// 截图工作线程回传给 `CompanionApp` 主循环的异步结果事件。
#[derive(Clone, Debug)]
pub enum ScreenshotEvent {
    /// 全局快捷键已按下（若未开启 `hide_pawkit_on_capture` 则原生线程已在 `<8ms` 内预抓好首帧）。
    HotkeyTriggered,
    /// 快捷键被系统其他软件占用时的温和状态变更。
    HotkeyConflict(String),
    HotkeyRegistered(String),
    CopiedToClipboard {
        width: u32,
        height: u32,
        auto_saved: Option<PathBuf>,
    },
    ColorPicked {
        hex: String,
        rgb: (u8, u8, u8),
    },
    SavedToFile(PathBuf),
    ShareFile(PathBuf),
    AddToShelf(PathBuf),
    OcrCopied {
        char_count: usize,
    },
    Notice {
        title: String,
        body: String,
    },
}

enum HotkeyWorkerCmd {
    Sync {
        installed_and_enabled: bool,
        hotkey: String,
        prime_on_hotkey: bool,
    },
    Shutdown,
}

struct PrimedCapture {
    frame: VirtualScreenFrame,
    fg_hwnd: isize,
}

/// 宿主级截图与全局热键协调服务。
pub struct ScreenshotService {
    event_tx: Sender<ScreenshotEvent>,
    event_rx: Receiver<ScreenshotEvent>,
    primed_frame: Arc<Mutex<Option<PrimedCapture>>>,
    hk_cmd_tx: Option<Sender<HotkeyWorkerCmd>>,
    last_synced_hk: Option<(bool, String, bool)>,
    pub hotkey_conflict_hint: Option<String>,
    wake_ui: Arc<dyn Fn() + Send + Sync>,
}

impl ScreenshotService {
    /// 创建零后台线程实例（`CompanionApp::new` 默认调用，无头测试零线程/零系统热键污染）。
    pub fn new_disabled(wake_ui: impl Fn() + Send + Sync + 'static) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        Self {
            event_tx,
            event_rx,
            primed_frame: Arc::new(Mutex::new(None)),
            hk_cmd_tx: None,
            last_synced_hk: None,
            hotkey_conflict_hint: None,
            wake_ui: Arc::new(wake_ui),
        }
    }

    pub fn is_session_active() -> bool {
        SESSION_IN_PROGRESS.load(Ordering::Acquire)
    }

    /// 同步全局快捷键监听状态（仅在真实桌面运行态按需启动轻量热键线程，无配置变化时零开销）。
    pub fn sync_hotkey_config(&mut self, tool_installed: bool, cfg: &ScreenshotConfig) {
        if cfg!(test) {
            return;
        }
        let want_enabled = tool_installed && cfg.hotkey_enabled;
        let canonical_hk = normalize_hotkey_or_default(&cfg.hotkey);
        let prime_on_hk = !cfg.hide_pawkit_on_capture;
        let sig = (want_enabled, canonical_hk.clone(), prime_on_hk);

        if self.last_synced_hk.as_ref() == Some(&sig) {
            return;
        }
        self.last_synced_hk = Some(sig);

        if self.hk_cmd_tx.is_none() && want_enabled {
            self.hk_cmd_tx = spawn_hotkey_worker(
                self.event_tx.clone(),
                self.primed_frame.clone(),
                self.wake_ui.clone(),
            );
        }
        if let Some(tx) = &self.hk_cmd_tx {
            let _ = tx.send(HotkeyWorkerCmd::Sync {
                installed_and_enabled: want_enabled,
                hotkey: canonical_hk,
                prime_on_hotkey: prime_on_hk,
            });
        }
        if !want_enabled {
            self.hotkey_conflict_hint = None;
        }
    }

    /// 非阻塞轮询所有已到达的截图/贴图/热键事件。
    pub fn poll_events(&mut self) -> Vec<ScreenshotEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            match &ev {
                ScreenshotEvent::HotkeyConflict(hk) => {
                    self.hotkey_conflict_hint =
                        Some(format!("快捷键 {hk} 已被其他软件占用，可在下方点击更换"));
                }
                ScreenshotEvent::HotkeyRegistered(_) => {
                    self.hotkey_conflict_hint = None;
                }
                _ => {}
            }
            out.push(ev);
        }
        out
    }

    /// 立即（或经 `delay_ms` 延时后）启动一次截图 / 全屏快截 / 屏幕取色会话。
    pub fn launch_capture(
        &self,
        mode: ScreenshotTriggerMode,
        delay_ms: u32,
        config: ScreenshotConfig,
        ai_config: AiQuotaConfig,
        prev_foreground_hwnd: isize,
    ) -> bool {
        if SESSION_IN_PROGRESS
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }

        // 若无延时且存在 2 秒内热键刚预抓好的首帧，直接零延迟复用（含瞬时捕获的前台 HWND）！
        let primed = if delay_ms == 0 {
            self.primed_frame
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .filter(|p| p.frame.captured_at.elapsed() <= PRIMED_FRAME_TTL)
        } else {
            let _ = self
                .primed_frame
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            None
        };

        let effective_prev_fg = primed
            .as_ref()
            .map(|p| p.fg_hwnd)
            .filter(|&h| h != 0)
            .unwrap_or(prev_foreground_hwnd);
        let primed_frame = primed.map(|p| p.frame);

        let event_tx = self.event_tx.clone();
        let wake_ui = self.wake_ui.clone();
        let exclude_own = config.hide_pawkit_on_capture;

        let spawned = std::thread::Builder::new()
            .name("pawkit-screenshot-session".into())
            .spawn(move || {
                struct SessionGuard;
                impl Drop for SessionGuard {
                    fn drop(&mut self) {
                        SESSION_IN_PROGRESS.store(false, Ordering::Release);
                    }
                }
                let _guard = SessionGuard;

                if delay_ms > 0 {
                    std::thread::sleep(Duration::from_millis(u64::from(delay_ms)));
                }

                let Some(frame) = primed_frame.or_else(|| capture_virtual_screen(exclude_own)) else {
                    let _ = event_tx.send(ScreenshotEvent::Notice {
                        title: "无法捕获当前屏幕画面".into(),
                        body: "请确认当前未处于锁屏或受保护安全桌面".into(),
                    });
                    (wake_ui)();
                    return;
                };

                run_overlay_session(OverlayLaunchParams {
                    frame,
                    mode,
                    config,
                    ai_config,
                    prev_foreground_hwnd: effective_prev_fg,
                    event_tx,
                    wake_ui,
                });
            })
            .is_ok();

        if !spawned {
            SESSION_IN_PROGRESS.store(false, Ordering::Release);
        }
        spawned
    }
}

impl Drop for ScreenshotService {
    fn drop(&mut self) {
        if let Some(tx) = self.hk_cmd_tx.take() {
            let _ = tx.send(HotkeyWorkerCmd::Shutdown);
        }
    }
}

#[cfg(windows)]
fn capture_external_foreground_hwnd() -> isize {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return 0;
        }
        let mut pid: u32 = 0;
        let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
        if tid == 0 || pid == 0 || pid == GetCurrentProcessId() {
            return 0;
        }
        fg.0 as isize
    }
}

#[cfg(windows)]
fn spawn_hotkey_worker(
    event_tx: Sender<ScreenshotEvent>,
    primed_slot: Arc<Mutex<Option<PrimedCapture>>>,
    wake_ui: Arc<dyn Fn() + Send + Sync>,
) -> Option<Sender<HotkeyWorkerCmd>> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        PeekMessageW, PostThreadMessageW, MSG, PM_REMOVE, WM_HOTKEY, WM_QUIT, WM_USER,
    };

    const HOTKEY_ID: i32 = 0x504B_5348; // 'PKSH'
    const WM_SYNC_HK: u32 = WM_USER + 77;

    let (cmd_tx, cmd_rx) = mpsc::channel::<HotkeyWorkerCmd>();
    let (tid_tx, tid_rx) = mpsc::channel::<u32>();

    std::thread::Builder::new()
        .name("pawkit-screenshot-hk".into())
        .spawn(move || unsafe {
            let tid = GetCurrentThreadId();
            let mut msg = MSG::default();
            // 强制创建线程消息队列后再通知发送端
            let _ = PeekMessageW(&mut msg, HWND::default(), WM_USER, WM_USER, PM_REMOVE);
            let _ = tid_tx.send(tid);

            let mut registered = false;
            let mut prime_immediately = true;

            let apply_sync = |cmd: HotkeyWorkerCmd,
                              reg: &mut bool,
                              prime_flag: &mut bool|
             -> bool {
                match cmd {
                    HotkeyWorkerCmd::Shutdown => return false,
                    HotkeyWorkerCmd::Sync {
                        installed_and_enabled,
                        hotkey,
                        prime_on_hotkey,
                    } => {
                        *prime_flag = prime_on_hotkey;
                        if *reg {
                            let _ = UnregisterHotKey(HWND::default(), HOTKEY_ID);
                            *reg = false;
                        }
                        if installed_and_enabled {
                            if let Some(parsed) = parse_hotkey_spec(&hotkey) {
                                let mods = HOT_KEY_MODIFIERS(parsed.modifiers | HK_MOD_NOREPEAT);
                                if RegisterHotKey(HWND::default(), HOTKEY_ID, mods, parsed.vk)
                                    .is_ok()
                                {
                                    *reg = true;
                                    let _ = event_tx.send(ScreenshotEvent::HotkeyRegistered(
                                        parsed.canonical,
                                    ));
                                    (wake_ui)();
                                } else {
                                    let _ = event_tx
                                        .send(ScreenshotEvent::HotkeyConflict(parsed.canonical));
                                    (wake_ui)();
                                }
                            }
                        }
                    }
                }
                true
            };

            loop {
                while let Ok(cmd) = cmd_rx.try_recv() {
                    if !apply_sync(cmd, &mut registered, &mut prime_immediately) {
                        if registered {
                            let _ = UnregisterHotKey(HWND::default(), HOTKEY_ID);
                        }
                        return;
                    }
                }

                let gm = windows::Win32::UI::WindowsAndMessaging::GetMessageW(
                    &mut msg,
                    HWND::default(),
                    0,
                    0,
                );
                if gm.0 <= 0 || msg.message == WM_QUIT {
                    break;
                }
                if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                    if crate::shell::dnd::should_suppress_hotkeys() {
                        continue;
                    }
                    if !ScreenshotService::is_session_active() {
                        let fg_hwnd = capture_external_foreground_hwnd();
                        // 预截图优化：按下快捷键瞬间零延迟冻结全屏首帧，定格一切悬停菜单/气泡！
                        if prime_immediately {
                            if let Some(frame) = capture_virtual_screen(false) {
                                *primed_slot.lock().unwrap_or_else(|e| e.into_inner()) =
                                    Some(PrimedCapture { frame, fg_hwnd });
                            }
                        }
                        let _ = event_tx.send(ScreenshotEvent::HotkeyTriggered);
                        (wake_ui)();
                    }
                } else if msg.message == WM_SYNC_HK {
                    // 仅用于唤醒 GetMessageW 消费 cmd_rx
                }
            }

            if registered {
                let _ = UnregisterHotKey(HWND::default(), HOTKEY_ID);
            }
        })
        .ok()?;

    let worker_tid = tid_rx.recv_timeout(Duration::from_secs(2)).ok()?;

    // 包装一个代理发送端，每次发送命令同步唤醒热键线程消息队列
    let (proxy_tx, proxy_rx) = mpsc::channel::<HotkeyWorkerCmd>();
    std::thread::Builder::new()
        .name("pawkit-screenshot-hk-relay".into())
        .spawn(move || {
            while let Ok(cmd) = proxy_rx.recv() {
                let is_shutdown = matches!(cmd, HotkeyWorkerCmd::Shutdown);
                let _ = cmd_tx.send(cmd);
                unsafe {
                    let _ = PostThreadMessageW(
                        worker_tid,
                        if is_shutdown { WM_QUIT } else { WM_SYNC_HK },
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
                if is_shutdown {
                    break;
                }
            }
        })
        .ok()?;

    Some(proxy_tx)
}

#[cfg(not(windows))]
fn spawn_hotkey_worker(
    _event_tx: Sender<ScreenshotEvent>,
    _primed_slot: Arc<Mutex<Option<PrimedCapture>>>,
    _wake_ui: Arc<dyn Fn() + Send + Sync>,
) -> Option<Sender<HotkeyWorkerCmd>> {
    None
}
