//! Windows 原生共享面板（`IDataTransferManagerInterop`）触发器。
//!
//! 关键工程细节：
//! - 系统共享面板只在宿主窗口处于前台时派发 `DataRequested`，而胶囊窗设置了 `WS_EX_NOACTIVATE`；
//! - 因此在用户点击「分享」的瞬间，于工作区避开胶囊的位置创建一个 1×1 临时可见前台窗，
//!   为该窗绑定 `DataTransferManager::DataRequested` 注入 `StorageFile` 列表并唤起原生共享面板；
//! - 共享结束、取消、焦点回到临时窗或 3 秒无响应时自动销毁该临时窗。

use std::path::{Path, PathBuf};

/// 仅允许可分享的常规实体文件进入 Windows 共享面板（跳过目录与 `.lnk`/`.url` 快捷方式）。
pub fn filter_shareable_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .filter(|p| {
            let Ok(meta) = std::fs::metadata(p) else {
                return false;
            };
            if !meta.is_file() {
                return false;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase());
            !matches!(ext.as_deref(), Some("lnk" | "url"))
        })
        .cloned()
        .collect()
}

/// 在显示器工作区内计算共享面板中心锚点，优先居中并避开顶部/停靠胶囊区域。
pub fn place_share_anchor(
    work: (i32, i32, i32, i32),
    avoid: Option<(i32, i32, i32, i32)>,
    sheet_px: (i32, i32),
) -> (i32, i32) {
    let (wl, wt, wr, wb) = work;
    let mid_x = wl + (wr - wl) / 2;
    let mid_y = wt + (wb - wt) / 2;
    let Some((al, at, ar, ab)) = avoid else {
        return (mid_x, mid_y);
    };
    if ar <= al || ab <= at {
        return (mid_x, mid_y);
    }
    let (sw, sh) = (sheet_px.0.max(1), sheet_px.1.max(1));
    let sl = mid_x - sw / 2;
    let st = mid_y - sh / 2;
    let sr = sl + sw;
    let sb = st + sh;
    let overlaps = sl < ar && sr > al && st < ab && sb > at;
    if !overlaps {
        return (mid_x, mid_y);
    }
    let bands = [
        (wl, wt, wr, at.max(wt)),
        (wl, ab.min(wb), wr, wb),
        (wl, wt, al.max(wl), wb),
        (ar.min(wr), wt, wr, wb),
    ];
    let center_of = |b: (i32, i32, i32, i32)| (b.0 + (b.2 - b.0) / 2, b.1 + (b.3 - b.1) / 2);
    let fit_of = |b: (i32, i32, i32, i32)| -> f32 {
        let bw = (b.2 - b.0).max(0) as f32;
        let bh = (b.3 - b.1).max(0) as f32;
        (bw / sw as f32).min(bh / sh as f32)
    };
    let mut best_fit_band: Option<((i32, i32), i64)> = None;
    for b in bands {
        if fit_of(b) >= 1.0 {
            let c = center_of(b);
            let dx = (c.0 - mid_x) as i64;
            let dy = (c.1 - mid_y) as i64;
            let d2 = dx * dx + dy * dy;
            if best_fit_band.is_none_or(|(_, prev)| d2 < prev) {
                best_fit_band = Some((c, d2));
            }
        }
    }
    if let Some((c, _)) = best_fit_band {
        return c;
    }
    bands
        .into_iter()
        .max_by(|a, b| fit_of(*a).total_cmp(&fit_of(*b)))
        .map(center_of)
        .unwrap_or((mid_x, mid_y))
}

/// 异步在独立 STA 线程中打开 Windows 原生共享面板（用于就近共享、邮件、系统共享目标）。
pub fn show_windows_share_sheet(paths: Vec<PathBuf>, title: String) -> bool {
    let shareable = filter_shareable_paths(&paths);
    if shareable.is_empty() {
        return false;
    }
    #[cfg(windows)]
    {
        let title_owned = if title.trim().is_empty() {
            if shareable.len() == 1 {
                shareable[0]
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            } else {
                format!("{} 个文件", shareable.len())
            }
        } else {
            title
        };
        std::thread::Builder::new()
            .name("pawkit-share-sheet".into())
            .spawn(move || {
                run_share_sheet_sta(shareable, title_owned);
            })
            .is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, title);
        false
    }
}

#[cfg(windows)]
fn run_share_sheet_sta(paths: Vec<PathBuf>, title: String) {
    use std::cell::Cell;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use windows::ApplicationModel::DataTransfer::{
        DataRequestedEventArgs, DataTransferManager,
    };
    use std::ffi::c_void;
    use std::marker::PhantomData;
    use std::sync::atomic::AtomicU32;
    use windows::Foundation::Collections::{
        IIterable, IIterable_Vtbl, IIterator, IIterator_Vtbl,
    };
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::{IStorageItem, StorageFile};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::IDataTransferManagerInterop;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
        GetMessageW, KillTimer, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
        SetTimer, TranslateMessage, MSG, WINDOW_EX_STYLE, WM_ACTIVATE, WM_CLOSE, WM_DESTROY,
        WM_TIMER, WNDCLASSW, WS_POPUP, WS_VISIBLE,
    };
    use windows::core::{
        w, IInspectable, IInspectable_Vtbl, IUnknown, IUnknown_Vtbl, Interface, GUID, HRESULT,
        HSTRING,
    };

    const IID_IAGILE_OBJECT: GUID = GUID::from_u128(0x94EA2B94_E9CC_49E0_C0FF_EE64CA8F5B90);
    const S_OK_HR: HRESULT = HRESULT(0);
    const E_NOINTERFACE_HR: HRESULT = HRESULT(0x8000_4002u32 as i32);
    const E_POINTER_HR: HRESULT = HRESULT(0x8000_4003u32 as i32);
    const E_BOUNDS_HR: HRESULT = HRESULT(0x8000_000Bu32 as i32);

    #[repr(transparent)]
    struct SyncVtbl<T>(T);
    unsafe impl<T> Sync for SyncVtbl<T> {}

    #[repr(C)]
    struct StorageItemIteratorObj {
        vtbl: &'static IIterator_Vtbl<IStorageItem>,
        refs: AtomicU32,
        items: Vec<IStorageItem>,
        index: std::sync::atomic::AtomicUsize,
    }

    impl StorageItemIteratorObj {
        unsafe fn new_raw(items: Vec<IStorageItem>) -> *mut c_void {
            let boxed = Box::new(Self {
                vtbl: &ITERATOR_VTBL.0,
                refs: AtomicU32::new(1),
                items,
                index: std::sync::atomic::AtomicUsize::new(0),
            });
            Box::into_raw(boxed) as *mut c_void
        }
    }

    unsafe extern "system" fn iter_qi(
        this: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() || iid.is_null() {
            return E_POINTER_HR;
        }
        let g = *iid;
        if g == IUnknown::IID
            || g == IInspectable::IID
            || g == IID_IAGILE_OBJECT
            || g == IIterator::<IStorageItem>::IID
        {
            iter_add_ref(this);
            *out = this;
            S_OK_HR
        } else {
            *out = std::ptr::null_mut();
            E_NOINTERFACE_HR
        }
    }

    unsafe extern "system" fn iter_add_ref(this: *mut c_void) -> u32 {
        let obj = &*(this as *const StorageItemIteratorObj);
        obj.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn iter_release(this: *mut c_void) -> u32 {
        let obj = &*(this as *const StorageItemIteratorObj);
        let prev = obj.refs.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this as *mut StorageItemIteratorObj));
            0
        } else {
            prev - 1
        }
    }

    unsafe extern "system" fn inspect_get_iids(
        _this: *mut c_void,
        count: *mut u32,
        values: *mut *mut GUID,
    ) -> HRESULT {
        if !count.is_null() {
            *count = 0;
        }
        if !values.is_null() {
            *values = std::ptr::null_mut();
        }
        S_OK_HR
    }

    unsafe extern "system" fn inspect_get_name(
        _this: *mut c_void,
        value: *mut *mut c_void,
    ) -> HRESULT {
        if !value.is_null() {
            *value = std::ptr::null_mut();
        }
        S_OK_HR
    }

    unsafe extern "system" fn inspect_get_trust(_this: *mut c_void, value: *mut i32) -> HRESULT {
        if !value.is_null() {
            *value = 0;
        }
        S_OK_HR
    }

    unsafe extern "system" fn iter_current(
        this: *mut c_void,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() {
            return E_POINTER_HR;
        }
        let obj = &*(this as *const StorageItemIteratorObj);
        let idx = obj.index.load(Ordering::Acquire);
        if let Some(item) = obj.items.get(idx) {
            *out = item.clone().into_raw();
            S_OK_HR
        } else {
            *out = std::ptr::null_mut();
            E_BOUNDS_HR
        }
    }

    unsafe extern "system" fn iter_has_current(this: *mut c_void, out: *mut bool) -> HRESULT {
        if out.is_null() {
            return E_POINTER_HR;
        }
        let obj = &*(this as *const StorageItemIteratorObj);
        *out = obj.index.load(Ordering::Acquire) < obj.items.len();
        S_OK_HR
    }

    unsafe extern "system" fn iter_move_next(this: *mut c_void, out: *mut bool) -> HRESULT {
        if out.is_null() {
            return E_POINTER_HR;
        }
        let obj = &*(this as *const StorageItemIteratorObj);
        let idx = obj.index.load(Ordering::Acquire);
        if idx < obj.items.len() {
            let next = idx + 1;
            obj.index.store(next, Ordering::Release);
            *out = next < obj.items.len();
        } else {
            *out = false;
        }
        S_OK_HR
    }

    unsafe extern "system" fn iter_get_many(
        this: *mut c_void,
        cap: u32,
        buf: *mut *mut c_void,
        actual: *mut u32,
    ) -> HRESULT {
        if actual.is_null() {
            return E_POINTER_HR;
        }
        let obj = &*(this as *const StorageItemIteratorObj);
        let mut copied = 0u32;
        if !buf.is_null() && cap > 0 {
            let mut idx = obj.index.load(Ordering::Acquire);
            while (copied as usize) < (cap as usize) && idx < obj.items.len() {
                *buf.add(copied as usize) = obj.items[idx].clone().into_raw();
                copied += 1;
                idx += 1;
            }
            obj.index.store(idx, Ordering::Release);
        }
        *actual = copied;
        S_OK_HR
    }

    static ITERATOR_VTBL: SyncVtbl<IIterator_Vtbl<IStorageItem>> = SyncVtbl(IIterator_Vtbl {
        base__: IInspectable_Vtbl {
            base: IUnknown_Vtbl {
                QueryInterface: iter_qi,
                AddRef: iter_add_ref,
                Release: iter_release,
            },
            GetIids: inspect_get_iids,
            GetRuntimeClassName: inspect_get_name,
            GetTrustLevel: inspect_get_trust,
        },
        Current: iter_current,
        HasCurrent: iter_has_current,
        MoveNext: iter_move_next,
        GetMany: iter_get_many,
        T: PhantomData,
    });

    #[repr(C)]
    struct StorageItemIterableObj {
        vtbl: &'static IIterable_Vtbl<IStorageItem>,
        refs: AtomicU32,
        items: Vec<IStorageItem>,
    }

    unsafe extern "system" fn iterable_qi(
        this: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() || iid.is_null() {
            return E_POINTER_HR;
        }
        let g = *iid;
        if g == IUnknown::IID
            || g == IInspectable::IID
            || g == IID_IAGILE_OBJECT
            || g == IIterable::<IStorageItem>::IID
        {
            iterable_add_ref(this);
            *out = this;
            S_OK_HR
        } else {
            *out = std::ptr::null_mut();
            E_NOINTERFACE_HR
        }
    }

    unsafe extern "system" fn iterable_add_ref(this: *mut c_void) -> u32 {
        let obj = &*(this as *const StorageItemIterableObj);
        obj.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn iterable_release(this: *mut c_void) -> u32 {
        let obj = &*(this as *const StorageItemIterableObj);
        let prev = obj.refs.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this as *mut StorageItemIterableObj));
            0
        } else {
            prev - 1
        }
    }

    unsafe extern "system" fn iterable_first(
        this: *mut c_void,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() {
            return E_POINTER_HR;
        }
        let obj = &*(this as *const StorageItemIterableObj);
        *out = StorageItemIteratorObj::new_raw(obj.items.clone());
        S_OK_HR
    }

    static ITERABLE_VTBL: SyncVtbl<IIterable_Vtbl<IStorageItem>> = SyncVtbl(IIterable_Vtbl {
        base__: IInspectable_Vtbl {
            base: IUnknown_Vtbl {
                QueryInterface: iterable_qi,
                AddRef: iterable_add_ref,
                Release: iterable_release,
            },
            GetIids: inspect_get_iids,
            GetRuntimeClassName: inspect_get_name,
            GetTrustLevel: inspect_get_trust,
        },
        First: iterable_first,
        T: PhantomData,
    });

    unsafe fn make_storage_item_iterable(items: Vec<IStorageItem>) -> IIterable<IStorageItem> {
        let raw = Box::into_raw(Box::new(StorageItemIterableObj {
            vtbl: &ITERABLE_VTBL.0,
            refs: AtomicU32::new(1),
            items,
        })) as *mut c_void;
        IIterable::<IStorageItem>::from_raw(raw)
    }

    const TIMEOUT_TIMER_ID: usize = 0x5348;

    thread_local! {
        static LEFT_FOREGROUND: Cell<bool> = const { Cell::new(false) };
        static REQUEST_SEEN: Cell<bool> = const { Cell::new(false) };
    }

    unsafe extern "system" fn host_wndproc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        if msg == WM_ACTIVATE {
            let active = (wp.0 & 0xFFFF) != 0;
            if !active {
                LEFT_FOREGROUND.with(|f| f.set(true));
            } else if LEFT_FOREGROUND.with(Cell::get) {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        if msg == WM_TIMER && wp.0 == TIMEOUT_TIMER_ID {
            if !REQUEST_SEEN.with(Cell::get) {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            } else {
                let _ = KillTimer(hwnd, TIMEOUT_TIMER_ID);
            }
            return LRESULT(0);
        }
        if msg == WM_CLOSE {
            let _ = KillTimer(hwnd, TIMEOUT_TIMER_ID);
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        if msg == WM_DESTROY {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        LEFT_FOREGROUND.with(|f| f.set(false));
        REQUEST_SEEN.with(|f| f.set(false));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(mon, &mut mi).as_bool() {
            (mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom)
        } else {
            (0, 0, 1920, 1040)
        };
        let (ax, ay) = place_share_anchor(work, None, (540, 540));

        let Ok(module) = GetModuleHandleW(None) else {
            if com_ok {
                CoUninitialize();
            }
            return;
        };
        let class = w!("PawkitShareHost");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(host_wndproc),
            hInstance: HINSTANCE(module.0),
            lpszClassName: class,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("小兜 · Pawkit"),
            WS_POPUP | WS_VISIBLE,
            ax,
            ay,
            1,
            1,
            None,
            None,
            HINSTANCE(module.0),
            None,
        ) else {
            if com_ok {
                CoUninitialize();
            }
            return;
        };

        let _ = SetForegroundWindow(hwnd);
        let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>();
        let Ok(interop) = interop else {
            let _ = DestroyWindow(hwnd);
            if com_ok {
                CoUninitialize();
            }
            return;
        };
        let Ok(manager): windows::core::Result<DataTransferManager> = interop.GetForWindow(hwnd) else {
            let _ = DestroyWindow(hwnd);
            if com_ok {
                CoUninitialize();
            }
            return;
        };

        let hwnd_raw = hwnd.0 as isize;
        let done_flag = Arc::new(AtomicBool::new(false));
        let done_in_cb = done_flag.clone();
        let handler = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
            move |_sender, args| {
                REQUEST_SEEN.with(|f| f.set(true));
                let Some(args) = args.as_ref() else {
                    return Ok(());
                };
                let request = args.Request()?;
                let deferral = request.GetDeferral()?;
                let mut storage_items: Vec<IStorageItem> = Vec::new();
                for path in &paths {
                    let hpath = HSTRING::from(path.as_os_str());
                    if let Ok(op) = StorageFile::GetFileFromPathAsync(&hpath) {
                        if let Ok(file) = op.get() {
                            if let Ok(item) = file.cast::<IStorageItem>() {
                                storage_items.push(item);
                            }
                        }
                    }
                }
                if storage_items.is_empty() {
                    let _ = request.FailWithDisplayText(&HSTRING::from("无法分享这些文件"));
                } else {
                    if let Ok(data) = request.Data() {
                        if let Ok(props) = data.Properties() {
                            let _ = props.SetTitle(&HSTRING::from(title.as_str()));
                        }
                        let iterable = make_storage_item_iterable(storage_items);
                        let _ = data.SetStorageItems(&iterable, true);
                        let close_h1 = hwnd_raw;
                        let done1 = done_in_cb.clone();
                        let _ = data.ShareCompleted(&TypedEventHandler::new(move |_, _| {
                            if !done1.swap(true, Ordering::Relaxed) {
                                let _ = PostMessageW(
                                    HWND(close_h1 as *mut _),
                                    WM_CLOSE,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                            Ok(())
                        }));
                        let close_h2 = hwnd_raw;
                        let done2 = done_in_cb.clone();
                        let _ = data.ShareCanceled(&TypedEventHandler::new(move |_, _| {
                            if !done2.swap(true, Ordering::Relaxed) {
                                let _ = PostMessageW(
                                    HWND(close_h2 as *mut _),
                                    WM_CLOSE,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                            Ok(())
                        }));
                    }
                }
                let _ = deferral.Complete();
                Ok(())
            },
        );

        let token = manager.DataRequested(&handler).ok();
        let _ = SetTimer(hwnd, TIMEOUT_TIMER_ID, 3_500, None);
        if interop.ShowShareUIForWindow(hwnd).is_err() {
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Some(tok) = token {
            let _ = manager.RemoveDataRequested(tok);
        }
        if com_ok {
            CoUninitialize();
        }
    }
}

/// 便捷判断路径集合中是否存在至少一个可分享常规文件。
pub fn has_shareable_file(paths: &[PathBuf]) -> bool {
    paths.iter().any(|p| is_shareable_file(p))
}

fn is_shareable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    !matches!(ext.as_deref(), Some("lnk" | "url"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_share_anchor_avoids_top_capsule_band() {
        let work = (0, 0, 1920, 1040);
        // 顶部胶囊在顶部 0..48，居中 540×540 面板在 250..790 不重叠，直接居中
        assert_eq!(place_share_anchor(work, Some((760, 0, 1160, 48)), (540, 540)), (960, 520));
        // 若胶囊挡住屏幕正中（y=480..560），应落到自由带宽里，且离开被挡区间
        let (_, y) = place_share_anchor(work, Some((0, 480, 1920, 560)), (400, 400));
        assert!(
            !(480..=560).contains(&y),
            "anchor y={y} should avoid central band"
        );
    }

    #[test]
    fn filter_shareable_paths_skips_shortcuts_and_directories() {
        let dir = std::env::temp_dir().join(format!("pawkit-share-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let pdf = dir.join("report.pdf");
        let lnk = dir.join("shortcut.lnk");
        std::fs::write(&pdf, b"pdf").unwrap();
        std::fs::write(&lnk, b"lnk").unwrap();

        let filtered = filter_shareable_paths(&[dir.join("sub"), lnk, pdf.clone()]);
        assert_eq!(filtered, vec![pdf]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
