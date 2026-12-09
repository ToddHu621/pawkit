//! 零侵入办公轻助手：
//! - 微信 / 企业微信 / 飞书 / 钉钉 / QQ 零卡死闪烁感知与后台安全唤起（`messenger`）；
//! - 蓝牙耳机与无线外设电量守望（`bluetooth`）；
//! - 密码安全剪贴板（`safe_clipboard`）与邮箱验证码只读叼信（`mail_otp`）；
//! - 全部后台化非阻塞的原生文件选择框、资源管理器异步打开与毛线球穿透式 OLE 文件拖出。

pub use pawkit_plugin_ai_quota as ai_quota;
pub use pawkit_plugin_ai_sessions as ai_sessions;
pub use pawkit_plugin_bluetooth as bluetooth;
pub use pawkit_plugin_calendar as calendar;
pub use pawkit_plugin_lyrics as lyrics;
pub use pawkit_plugin_mail_otp as mail_otp;
pub use pawkit_plugin_messenger as messenger;
pub use pawkit_plugin_perf_monitor as perf_monitor;
pub use pawkit_plugin_clipboard as safe_clipboard;
pub use pawkit_plugin_stock_watch as stock_watch;
pub mod audio_mixer;
pub mod island_sound;
pub mod offline_translate;
pub mod screenshot;
pub(crate) mod shelf_metadata;
pub mod toolbox_data;
pub mod window_pin;

pub use ai_quota::{
    discover_local_accounts, AiAccount, AiAccountSnapshot, AiAccountStatus, AiDisplayMode,
    AiLocalTokenSummary, AiProvider, AiProviderGroup, AiQuotaConfig, AiQuotaService,
    AiQuotaStateSnapshot, AiQuotaWindow, AiRegion, AiWalletSummary, RelayFlavor,
};
pub use ai_sessions::{
    build_deep_link_uri, format_relative_age, validate_thread_id, AgentProvider, AgentSession,
    AgentSessionSnapshot, AiSessionService, AiSessionsConfig, PhaseSource, SessionHookEvent,
    SessionHookKind, SessionKey, SessionOrigin, SessionPhase, SessionTransition,
};
pub use bluetooth::{BluetoothCareService, BtDevice, BtDeviceKind};
pub use calendar::{
    CalendarConfig, CalendarConnectionStatus, CalendarEvent, CalendarMeetingReminder,
    CalendarReminderChoice, CalendarService, CalendarSnapshot, CalendarSource,
    UndoLocalCalendarOutcome,
};
pub use lyrics::{
    LyricLine, LyricsConfig, LyricsDoc, LyricsService, LyricsSnapshot, SyncState,
};
pub use messenger::{MessengerClient, MessengerFlashService, MessengerTickOutcome, UnreadItem};
pub use perf_monitor::{
    CapsulePerfText, DiskDriveItem, GpuEngineItem, PerfMetricKind, PerfMonitorService,
    PerfSampleDemand, PerfSnapshot, ProcessPerfItem, PERF_HISTORY_LEN,
};
pub use stock_watch::{
    default_index_ids, default_indices, AdjustMode, BatchPasteEntry, DailyBar, DataFreshness,
    KlineSeries, Market, QuoteSnapshot, QuoteStatus, SearchCandidate, SecurityId, SecurityKind,
    StockColorScheme, StockHolding, StockStateSnapshot, StockWatchConfig, StockWatchService,
    TradingSession, VolumeUnit, DEFAULT_INDICES,
};

use crate::shell::resources::{FILE_DIALOG, SHELL_OPEN};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex};

/// 在模态 `SHDoDragDrop` 期间在指针旁显示轻巧透明、不抢焦点且穿透点击的操作浮标（复制 / 移动）。
#[cfg(windows)]
fn spawn_drag_copy_hint(
    hint_label: String,
) -> Option<(
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::thread::JoinHandle<()>,
)> {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();
    let handle = std::thread::Builder::new()
        .name("pawkit-drag-hint".into())
        .spawn(move || unsafe {
            use windows::core::w;
            use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
            use windows::Win32::Graphics::Gdi::{
                CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, DrawTextW,
                FillRect, FrameRgn, GetMonitorInfoW, MonitorFromPoint, SelectObject, SetBkMode,
                SetTextColor, SetWindowRgn, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HGDIOBJ,
                MONITORINFO, MONITOR_DEFAULTTONEAREST, TRANSPARENT,
            };
            use windows::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows::Win32::UI::HiDpi::GetDpiForWindow;
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
                GetWindowLongPtrW, PeekMessageW, RegisterClassW, SetLayeredWindowAttributes,
                SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, GWLP_USERDATA,
                HWND_TOPMOST, LWA_ALPHA, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOSIZE, SW_SHOWNA,
                WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
            };

            unsafe extern "system" fn hint_wndproc(
                hwnd: HWND,
                msg: u32,
                wp: WPARAM,
                lp: LPARAM,
            ) -> LRESULT {
                if msg == WM_ERASEBKGND {
                    return LRESULT(1);
                }
                if msg == WM_PAINT {
                    let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
                    let hdc = windows::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
                    let mut rc = RECT::default();
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
                    let bg = CreateSolidBrush(COLORREF(0x00F6_FBFF));
                    FillRect(hdc, &rc, bg);
                    let _ = DeleteObject(bg);

                    let border_rgn = CreateRoundRectRgn(0, 0, rc.right, rc.bottom, 14, 14);
                    let border_br = CreateSolidBrush(COLORREF(0x0092_ADC6));
                    let _ = FrameRgn(hdc, border_rgn, border_br, 1, 1);
                    let _ = DeleteObject(border_br);
                    let _ = DeleteObject(border_rgn);

                    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                    let fh = -((12 * dpi + 36) / 72);
                    let font = CreateFontW(
                        fh,
                        0,
                        0,
                        0,
                        600,
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        5,
                        0,
                        w!("Microsoft YaHei UI"),
                    );
                    let old_f: HGDIOBJ = SelectObject(hdc, font);
                    SetBkMode(hdc, TRANSPARENT);
                    SetTextColor(hdc, COLORREF(0x0016_1F2C));
                    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Vec<u16>;
                    let mut fallback: Vec<u16> = "复制 · 拖入接收\0".encode_utf16().collect();
                    let buf: &mut [u16] = if !ptr.is_null() {
                        let v = &*ptr;
                        fallback = v.clone();
                        let len = fallback.len().saturating_sub(1);
                        &mut fallback[..len]
                    } else {
                        let len = fallback.len() - 1;
                        &mut fallback[..len]
                    };
                    let _ = DrawTextW(hdc, buf, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                    SelectObject(hdc, old_f);
                    let _ = DeleteObject(font);
                    let _ = windows::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }

            let Ok(hinst) = GetModuleHandleW(None) else {
                return;
            };
            let class = w!("PawkitDragCopyHint");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(hint_wndproc),
                hInstance: hinst.into(),
                lpszClassName: class,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let label_wide: Box<Vec<u16>> =
                Box::new(hint_label.encode_utf16().chain(Some(0)).collect());
            let label_ptr = Box::into_raw(label_wide);

            let Ok(hwnd) = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST,
                class,
                w!("小兜 · Pawkit"),
                WS_POPUP,
                0,
                0,
                132,
                28,
                None,
                None,
                hinst,
                None,
            ) else {
                let _ = Box::from_raw(label_ptr);
                return;
            };
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, label_ptr as isize);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let w_px = (132 * dpi as i32) / 96;
            let h_px = (28 * dpi as i32) / 96;
            let rad_px = (14 * dpi as i32) / 96;
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, w_px, h_px, SWP_NOACTIVATE);
            let rgn = CreateRoundRectRgn(0, 0, w_px + 1, h_px + 1, rad_px, rad_px);
            if !rgn.0.is_null() && SetWindowRgn(hwnd, rgn, false) == 0 {
                let _ = DeleteObject(rgn);
            }
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 238, LWA_ALPHA);
            let _ = ShowWindow(hwnd, SW_SHOWNA);

            while !stop_bg.load(Ordering::Relaxed) {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
                    let mut mi = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    let (left, top, right, bottom) = if GetMonitorInfoW(mon, &mut mi).as_bool() {
                        (
                            mi.rcMonitor.left,
                            mi.rcMonitor.top,
                            mi.rcMonitor.right,
                            mi.rcMonitor.bottom,
                        )
                    } else {
                        (0, 0, 1920, 1080)
                    };
                    let mut x = pt.x + (18 * dpi as i32) / 96;
                    let mut y = pt.y + (22 * dpi as i32) / 96;
                    if x + w_px > right {
                        x = (pt.x - (12 * dpi as i32) / 96 - w_px).max(left);
                    }
                    if y + h_px > bottom {
                        y = (pt.y - (12 * dpi as i32) / 96 - h_px).max(top);
                    }
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        x,
                        y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                std::thread::sleep(std::time::Duration::from_millis(14));
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(hwnd);
            let _ = Box::from_raw(label_ptr);
        })
        .ok()?;
    Some((stop, handle))
}

/// 从置物架以复制（`DROPEFFECT_COPY`）或移动（`DROPEFFECT_MOVE`）模式原生拖出单个或多个文件。
pub fn drag_files_out(paths: &[PathBuf], move_mode: bool) {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        use std::sync::atomic::Ordering;
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::IDataObject;
        use windows::Win32::System::Ole::{
            OleInitialize, OleUninitialize, DROPEFFECT_COPY, DROPEFFECT_MOVE,
        };
        use windows::Win32::UI::Shell::Common::ITEMIDLIST;
        use windows::Win32::UI::Shell::{
            ILCreateFromPathW, ILFree, IShellFolder, SHBindToParent, SHCreateDataObject,
            SHDoDragDrop,
        };

        let existing: Vec<&PathBuf> = paths.iter().filter(|p| p.exists()).collect();
        if existing.is_empty() {
            return;
        }
        crate::shell::native_stage::clear_ui_hit_rects_for_ole_drag();
        let verb = if move_mode { "移动" } else { "复制" };
        let label = if existing.len() > 1 {
            format!("{verb} {} 项 · 拖入", existing.len())
        } else {
            format!("{verb} · 拖入接收")
        };
        let hint = spawn_drag_copy_hint(label);
        let ole_ok = OleInitialize(None).is_ok();
        let effects = if move_mode {
            DROPEFFECT_MOVE | DROPEFFECT_COPY
        } else {
            DROPEFFECT_COPY
        };

        // 优先尝试同目录批量绑定；若跨目录则使用顶层绝对 PIDL 构造复合 IDataObject。
        let mut owned_pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(existing.len());
        for p in &existing {
            let wide: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
            let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
            if !pidl.is_null() {
                owned_pidls.push(pidl);
            }
        }
        if !owned_pidls.is_empty() {
            let same_parent = existing.len() > 1
                && existing
                    .windows(2)
                    .all(|w| w[0].parent() == w[1].parent());
            let data_obj: Option<IDataObject> = if owned_pidls.len() == 1 || same_parent {
                let mut children: Vec<*const ITEMIDLIST> = Vec::with_capacity(owned_pidls.len());
                let mut parent_folder: Option<IShellFolder> = None;
                for &pidl in &owned_pidls {
                    let mut child = std::ptr::null_mut();
                    if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl, Some(&mut child)) {
                        if parent_folder.is_none() {
                            parent_folder = Some(folder);
                        }
                        children.push(child as *const _);
                    }
                }
                parent_folder.and_then(|folder| folder.GetUIObjectOf(None, &children, None).ok())
            } else {
                let const_pidls: Vec<*const ITEMIDLIST> =
                    owned_pidls.iter().map(|&p| p as *const _).collect();
                SHCreateDataObject(None, Some(&const_pidls), None).ok()
            };
            if let Some(obj) = data_obj {
                let _ = SHDoDragDrop(None, &obj, None, effects);
            }
            for pidl in owned_pidls {
                ILFree(Some(pidl));
            }
        }
        if let Some((stop, handle)) = hint {
            stop.store(true, Ordering::Relaxed);
            let _ = handle.join();
        }
        if ole_ok {
            OleUninitialize();
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, move_mode);
    }
}

/// 从毛线球收纳篮中以只读复制（`DROPEFFECT_COPY`）模式原生拖出单个文件。
pub fn drag_file_out(path: &Path) {
    drag_files_out(&[path.to_path_buf()], false);
}

/// 异步单槽位原生文件选择器：在独立 STA 后台线程运行 `IFileOpenDialog`，绝不卡住主窗口动画与绘制。
#[derive(Default)]
pub struct ShelfFilePicker {
    rx: Mutex<Option<mpsc::Receiver<Vec<PathBuf>>>>,
}

impl ShelfFilePicker {
    pub fn request_pick(&self, on_done: impl FnOnce() + Send + 'static) -> bool {
        let mut guard = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            return false;
        }
        let (tx, rx) = mpsc::channel();
        if FILE_DIALOG
            .spawn(move || {
                let picked = pick_files_blocking_sta();
                let _ = tx.send(picked);
                on_done();
            })
            .is_some()
        {
            *guard = Some(rx);
            true
        } else {
            false
        }
    }

    /// 当前是否正在等待原生文件选择对话框返回，用于保护抽屉不被文件选择器触发的失焦误关闭。
    pub fn is_busy(&self) -> bool {
        self.rx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub fn poll_picked(&self) -> Option<Vec<PathBuf>> {
        let mut guard = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        let rx = guard.as_ref()?;
        match rx.try_recv() {
            Ok(files) => {
                *guard = None;
                Some(files)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                *guard = None;
                Some(Vec::new())
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}

fn pick_files_blocking_sta() -> Vec<PathBuf> {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::*;

        let com_inited =
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let out = (|| -> Vec<PathBuf> {
            let Ok(dialog) =
                CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_ALL)
            else {
                return Vec::new();
            };
            let _ =
                dialog.SetOptions(FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_ALLOWMULTISELECT);
            let _ = dialog.SetTitle(&HSTRING::from("选择交给小兜毛线球暂存的常用文件"));
            if dialog.Show(None).is_err() {
                return Vec::new();
            }
            let Ok(items) = dialog.GetResults() else {
                return Vec::new();
            };
            let count = items.GetCount().unwrap_or(0);
            let mut files = Vec::new();
            for i in 0..count {
                if let Ok(item) = items.GetItemAt(i) {
                    if let Ok(ptr) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                        if let Ok(text) = ptr.to_string() {
                            files.push(PathBuf::from(text));
                        }
                        CoTaskMemFree(Some(ptr.0 as _));
                    }
                }
            }
            files
        })();
        if com_inited {
            CoUninitialize();
        }
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// 异步原生文件夹选择器（用于设置页选择本地歌词目录等，运行于独立 STA 线程不卡主界面）。
pub fn spawn_pick_folder(
    title: &'static str,
    on_done: impl FnOnce() + Send + 'static,
) -> Option<mpsc::Receiver<Option<PathBuf>>> {
    let (tx, rx) = mpsc::channel();
    FILE_DIALOG
        .spawn(move || {
            let picked = pick_single_path_blocking_sta(title, true, None);
            let _ = tx.send(picked);
            on_done();
        })
        .map(|_| rx)
}

/// 异步原生单文件保存选择器（在独立 STA 后台线程运行 `IFileSaveDialog`，不阻塞界面绘制）。
pub fn spawn_save_single_file(
    title: &'static str,
    default_file_name: String,
    default_ext: &'static str,
    filter_name: &'static str,
    filter_spec: &'static str,
    on_done: impl FnOnce() + Send + 'static,
) -> Option<mpsc::Receiver<Option<PathBuf>>> {
    let (tx, rx) = mpsc::channel();
    FILE_DIALOG
        .spawn(move || {
            let picked = save_single_path_blocking_sta(
                title,
                &default_file_name,
                default_ext,
                filter_name,
                filter_spec,
            );
            let _ = tx.send(picked);
            on_done();
        })
        .map(|_| rx)
}

fn save_single_path_blocking_sta(
    title: &str,
    default_file_name: &str,
    default_ext: &str,
    filter_name: &str,
    filter_spec: &str,
) -> Option<PathBuf> {
    #[cfg(windows)]
    unsafe {
        use windows::core::{HSTRING, PCWSTR};
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::*;

        let com_inited =
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let out = (|| -> Option<PathBuf> {
            let dialog =
                CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
            let opts = FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_OVERWRITEPROMPT;
            let _ = dialog.SetOptions(opts);
            let _ = dialog.SetTitle(&HSTRING::from(title));
            let _ = dialog.SetFileName(&HSTRING::from(default_file_name));
            let _ = dialog.SetDefaultExtension(&HSTRING::from(default_ext));
            let h_name = HSTRING::from(filter_name);
            let h_spec = HSTRING::from(filter_spec);
            let all_name = HSTRING::from("所有文件");
            let all_spec = HSTRING::from("*.*");
            let filters = [
                COMDLG_FILTERSPEC {
                    pszName: PCWSTR(h_name.as_ptr()),
                    pszSpec: PCWSTR(h_spec.as_ptr()),
                },
                COMDLG_FILTERSPEC {
                    pszName: PCWSTR(all_name.as_ptr()),
                    pszSpec: PCWSTR(all_spec.as_ptr()),
                },
            ];
            let _ = dialog.SetFileTypes(&filters);
            if dialog.Show(None).is_err() {
                return None;
            }
            let item = dialog.GetResult().ok()?;
            let ptr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = ptr.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(ptr.0 as _));
            path
        })();
        if com_inited {
            CoUninitialize();
        }
        out
    }
    #[cfg(not(windows))]
    {
        let _ = (title, default_file_name, default_ext, filter_name, filter_spec);
        None
    }
}

/// 异步原生单文件选择器（支持扩展名筛选，如 `.ics` 日历文件）。
pub fn spawn_pick_single_file(
    title: &'static str,
    filter_name: &'static str,
    filter_spec: &'static str,
    on_done: impl FnOnce() + Send + 'static,
) -> Option<mpsc::Receiver<Option<PathBuf>>> {
    let (tx, rx) = mpsc::channel();
    FILE_DIALOG
        .spawn(move || {
            let picked = pick_single_path_blocking_sta(title, false, Some((filter_name, filter_spec)));
            let _ = tx.send(picked);
            on_done();
        })
        .map(|_| rx)
}

fn pick_single_path_blocking_sta(
    title: &str,
    pick_folder: bool,
    filter: Option<(&str, &str)>,
) -> Option<PathBuf> {
    #[cfg(windows)]
    unsafe {
        use windows::core::{HSTRING, PCWSTR};
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::*;

        let com_inited =
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let out = (|| -> Option<PathBuf> {
            let dialog =
                CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
            let opts = if pick_folder {
                FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_PICKFOLDERS
            } else {
                FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST
            };
            let _ = dialog.SetOptions(opts);
            let _ = dialog.SetTitle(&HSTRING::from(title));
            if let Some((name, spec)) = filter {
                let h_name = HSTRING::from(name);
                let h_spec = HSTRING::from(spec);
                let all_name = HSTRING::from("所有文件");
                let all_spec = HSTRING::from("*.*");
                let filters = [
                    COMDLG_FILTERSPEC {
                        pszName: PCWSTR(h_name.as_ptr()),
                        pszSpec: PCWSTR(h_spec.as_ptr()),
                    },
                    COMDLG_FILTERSPEC {
                        pszName: PCWSTR(all_name.as_ptr()),
                        pszSpec: PCWSTR(all_spec.as_ptr()),
                    },
                ];
                let _ = dialog.SetFileTypes(&filters);
            }
            if dialog.Show(None).is_err() {
                return None;
            }
            let item = dialog.GetResult().ok()?;
            let ptr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = ptr.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(ptr.0 as _));
            path
        })();
        if com_inited {
            CoUninitialize();
        }
        out
    }
    #[cfg(not(windows))]
    {
        let _ = (title, pick_folder, filter);
        None
    }
}

/// 在有界后台 STA 线程用系统默认关联应用打开文件或所在目录，绝不在 UI 线程同步等待 `ShellExecuteW` / DDE。
pub fn open_file_or_reveal(path: &Path, reveal_in_folder: bool) {
    let owned = path.to_path_buf();
    let _ = SHELL_OPEN.spawn(move || {
        #[cfg(windows)]
        unsafe {
            use std::os::windows::ffi::OsStrExt;
            use windows::core::{w, PCWSTR};
            use windows::Win32::System::Com::{
                CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            };
            use windows::Win32::UI::Shell::{
                ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteExW,
                SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
            };
            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

            let com = CoInitializeEx(
                None,
                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
            )
            .is_ok();

            let shell_open_path = |target: &Path| {
                let wide: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
                let mut info = SHELLEXECUTEINFOW {
                    cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
                    lpVerb: w!("open"),
                    lpFile: PCWSTR(wide.as_ptr()),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                let _ = ShellExecuteExW(&mut info);
            };

            if reveal_in_folder {
                let wide: Vec<u16> = owned
                    .as_os_str()
                    .encode_wide()
                    .map(|u| if u == b'/' as u16 { b'\\' as u16 } else { u })
                    .chain(Some(0))
                    .collect();
                let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
                let revealed = if !pidl.is_null() {
                    let ok = SHOpenFolderAndSelectItems(pidl.cast_const(), None, 0).is_ok();
                    ILFree(Some(pidl));
                    ok
                } else {
                    false
                };
                if !revealed {
                    let fallback = owned
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .unwrap_or(owned.as_path());
                    shell_open_path(fallback);
                }
            } else {
                shell_open_path(&owned);
            }

            if com {
                CoUninitialize();
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (owned, reveal_in_folder);
        }
    });
}
