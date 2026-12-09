//! 截图双格式剪贴板输出（`CF_DIBV5` + `"PNG"`）、色值/文本复制、PNG/JPEG 编码落盘与原生保存对话框。

use chrono::Local;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, RgbaImage};
use std::path::{Path, PathBuf};

/// 生成默认带时间戳的截图文件名（如 `Pawkit_2026-12-08_10-45-12.png`）。
pub fn default_screenshot_filename(ext: &str) -> String {
    let clean_ext = ext.trim_start_matches('.');
    format!(
        "Pawkit_{}.{}",
        Local::now().format("%Y-%m-%d_%H-%M-%S"),
        if clean_ext.is_empty() { "png" } else { clean_ext }
    )
}

/// 将 `RgbaImage` 编码为标准 PNG 字节流。
pub fn encode_rgba_to_png(rgba: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    PngEncoder::new_with_quality(&mut buf, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("PNG 编码失败：{e}"))?;
    Ok(buf)
}

/// 将 `RgbaImage` 编码为 BITMAPV5HEADER（`CF_DIBV5`，自底向上 BGRA 32-bit 位图，兼容微信/QQ/飞书/Word/IDE）。
pub fn encode_rgba_to_dibv5(rgba: &RgbaImage) -> Vec<u8> {
    let mut bytes = vec![0u8; 124];
    let raw_len = rgba.as_raw().len() as u32;
    for (offset, value) in [
        (0usize, 124u32),
        (4, rgba.width()),
        (8, rgba.height()),
        (12, 1 | (32 << 16)),
        (16, 3), // BI_BITFIELDS
        (20, raw_len),
        (40, 0x00FF_0000), // R mask
        (44, 0x0000_FF00), // G mask
        (48, 0x0000_00FF), // B mask
        (52, 0xFF00_0000), // A mask
        (56, 0x7352_4742), // LCS_sRGB ('sRGB')
        (108, 4),          // LCS_GM_IMAGES
    ] {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes.reserve(rgba.as_raw().len());
    let stride = (rgba.width() as usize) * 4;
    for row in rgba.as_raw().chunks_exact(stride).rev() {
        for px in row.as_chunks::<4>().0 {
            bytes.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    bytes
}

/// 以 `CF_DIBV5` + 注册 `"PNG"` 双格式原子写入系统剪贴板（含占用退避重试）。
#[cfg(windows)]
pub fn copy_rgba_to_clipboard(rgba: &RgbaImage) -> Result<(), String> {
    use windows::core::w;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW,
    };

    const CF_DIBV5_ID: u32 = 17;

    if rgba.width() == 0 || rgba.height() == 0 {
        return Err("图像尺寸为空".into());
    }
    let png_bytes = encode_rgba_to_png(rgba)?;
    let dib_bytes = encode_rgba_to_dibv5(rgba);

    unsafe {
        let mut opened = false;
        for attempt in 0..8 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(12 + attempt * 8));
        }
        if !opened {
            return Err("系统剪贴板正被其他程序占用，请稍后重试".into());
        }

        let res = (|| -> Result<(), String> {
            let _ = EmptyClipboard();

            // 1. 写入 CF_DIBV5
            write_global_clipboard_blob(CF_DIBV5_ID, &dib_bytes)?;

            // 2. 写入注册格式 "PNG"（供浏览器、Figma、Notion、现代聊天客户端无损读取）
            let cf_png = RegisterClipboardFormatW(w!("PNG"));
            if cf_png != 0 {
                let _ = write_global_clipboard_blob(cf_png, &png_bytes);
            }
            Ok(())
        })();

        let _ = CloseClipboard();
        res
    }
}

#[cfg(windows)]
unsafe fn write_global_clipboard_blob(format_id: u32, data: &[u8]) -> Result<(), String> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::SetClipboardData;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    let hmem = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1))
        .map_err(|e| format!("分配剪贴板内存失败：{e}"))?;
    let locked = GlobalLock(hmem);
    if locked.is_null() {
        let _ = GlobalFree(hmem);
        return Err("锁定剪贴板内存失败".into());
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), locked as *mut u8, data.len());
    let _ = GlobalUnlock(hmem);

    if SetClipboardData(format_id, HANDLE(hmem.0)).is_err() {
        let _ = GlobalFree(hmem);
        return Err("写入剪贴板数据失败".into());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn copy_rgba_to_clipboard(_rgba: &RgbaImage) -> Result<(), String> {
    Ok(())
}

/// 将 UTF-16 文本写入 Windows 剪贴板（用于 `C` 键复制色值、OCR 复制全文与译文复制）。
#[cfg(windows)]
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard};

    const CF_UNICODETEXT_ID: u32 = 13;

    let mut wide_bytes: Vec<u8> = Vec::with_capacity((text.len() + 1) * 2);
    for u in text.encode_utf16().chain(std::iter::once(0u16)) {
        wide_bytes.extend_from_slice(&u.to_le_bytes());
    }

    unsafe {
        let mut opened = false;
        for attempt in 0..8 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10 + attempt * 6));
        }
        if !opened {
            return Err("系统剪贴板正被占用".into());
        }
        let _ = EmptyClipboard();
        let res = write_global_clipboard_blob(CF_UNICODETEXT_ID, &wide_bytes);
        let _ = CloseClipboard();
        res
    }
}

#[cfg(not(windows))]
pub fn copy_text_to_clipboard(_text: &str) -> Result<(), String> {
    Ok(())
}

/// 按目标扩展名（`.jpg` / `.jpeg` 或默认 `.png`）将 `RgbaImage` 原子落盘至指定路径。
pub fn save_rgba_to_path(rgba: &RgbaImage, path: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let is_jpeg = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg"));

    let bytes = if is_jpeg {
        let rgb = image::DynamicImage::ImageRgba8(rgba.clone()).into_rgb8();
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 94)
            .encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )
            .map_err(|e| format!("JPEG 编码失败：{e}"))?;
        out
    } else {
        encode_rgba_to_png(rgba)?
    };

    pawkit_core::fs_util::atomic_write(path, &bytes)
        .map_err(|e| format!("写入截图文件失败：{e}"))?;
    Ok(path.to_path_buf())
}

/// 将截图持久化保存至 `%APPDATA%\Pawkit\screenshots\` 目录（供放入毛线球文件架及系统原生分享使用）。
pub fn save_rgba_to_staging_shelf_dir(rgba: &RgbaImage) -> Result<PathBuf, String> {
    let dir = pawkit_core::fs_util::config_dir().join("screenshots");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建截图缓存目录失败：{e}"))?;
    prune_old_staged_screenshots(&dir, 48);
    let path = dir.join(default_screenshot_filename("png"));
    save_rgba_to_path(rgba, &path)
}

fn prune_old_staged_screenshots(dir: &Path, keep_latest: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            Some((mtime, e.path()))
        })
        .collect();
    if entries.len() <= keep_latest {
        return;
    }
    entries.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, old_path) in entries.into_iter().skip(keep_latest) {
        let _ = std::fs::remove_file(old_path);
    }
}

/// 在当前 STA 线程弹出 Windows 11 原生保存文件对话框（支持 PNG 与 JPEG 双过滤器）。
#[cfg(windows)]
pub fn prompt_save_screenshot_dialog(owner: Option<isize>) -> Option<PathBuf> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileSaveDialog, IFileSaveDialog, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT,
        FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
    };

    unsafe {
        let com_inited =
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let out = (|| -> Option<PathBuf> {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
            let _ = dialog.SetOptions(FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_OVERWRITEPROMPT);
            let _ = dialog.SetTitle(&HSTRING::from("保存截图到本地"));
            let _ = dialog.SetFileName(&HSTRING::from(default_screenshot_filename("png")));
            let _ = dialog.SetDefaultExtension(&HSTRING::from("png"));

            let png_name = HSTRING::from("PNG 无损图像 (*.png)");
            let png_spec = HSTRING::from("*.png");
            let jpg_name = HSTRING::from("JPEG 图像 (*.jpg;*.jpeg)");
            let jpg_spec = HSTRING::from("*.jpg;*.jpeg");
            let filters = [
                COMDLG_FILTERSPEC {
                    pszName: PCWSTR(png_name.as_ptr()),
                    pszSpec: PCWSTR(png_spec.as_ptr()),
                },
                COMDLG_FILTERSPEC {
                    pszName: PCWSTR(jpg_name.as_ptr()),
                    pszSpec: PCWSTR(jpg_spec.as_ptr()),
                },
            ];
            let _ = dialog.SetFileTypes(&filters);
            let owner_hwnd = owner.map_or(HWND::default(), |h| HWND(h as *mut _));
            if dialog.Show(owner_hwnd).is_err() {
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
}

#[cfg(not(windows))]
pub fn prompt_save_screenshot_dialog(_owner: Option<isize>) -> Option<PathBuf> {
    None
}
