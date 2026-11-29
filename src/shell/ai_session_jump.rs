//! AI 会话安全跳转与前台抑制辅助：
//! - 严格白名单构造 `codex://threads/<thread_id>`，绝不接受或透传任意原始 URI；
//! - 通过有界 `SHELL_OPEN` 后台通道在 STA COM 套间中调用 `ShellExecuteW` 并校验返回码；
//! - 读取前台窗口进程路径，用于在 Codex 桌面端已位于前台时抑制重复弹窗提醒。

/// 校验 AI 会话 `thread_id` 是否满足严格安全字符集与格式约束。
///
/// 规则：
/// - 非空且长度不超过 128 字节；
/// - 不能为 `"new"`（不区分大小写）；
/// - 仅允许 ASCII 字母、数字及 `'-'` / `'_'` / `'.'`；
/// - 不能以 `'.'` 开头或结尾，且不能包含 `".."`（同时天然排除 `/`, `\`, `?`, `#`, `:`, 空白与控制字符）。
pub fn validate_session_thread_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 128 {
        return false;
    }
    if id.eq_ignore_ascii_case("new") {
        return false;
    }
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// 仅依据严格白名单构造允许跳转的会话深度链接，绝不透传外部原始 URI。
pub fn build_allowed_session_uri(provider: &str, thread_id: &str) -> Option<String> {
    if !provider.eq_ignore_ascii_case("codex") {
        return None;
    }
    if !validate_session_thread_id(thread_id) {
        return None;
    }
    Some(format!("codex://threads/{thread_id}"))
}

/// 判断给定可执行文件路径是否属于 Codex 桌面客户端进程（纯函数，便于跨平台单元测试）。
///
/// 匹配规则（不区分大小写）：
/// - 路径中包含 `openai.codex`（覆盖 Windows MSIX `WindowsApps\OpenAI.Codex_*\...\ChatGPT.exe` 等）；
/// - 或可执行文件名主干（去除 `.exe` 后）严格等于 `codex`。
pub fn is_codex_desktop_process_path(exe_path: &str) -> bool {
    let trimmed = exe_path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("openai.codex") {
        return true;
    }
    let file_name = lower.rsplit(['\\', '/']).next().unwrap_or("");
    let stem = match file_name.rsplit_once('.') {
        Some((base, "exe")) => base,
        None => file_name,
        Some(_) => return false,
    };
    stem == "codex"
}

/// 判断给定可执行文件路径是否属于 Claude Code / Claude 桌面客户端进程（纯函数，便于跨平台单测）。
pub fn is_claude_process_path(exe_path: &str) -> bool {
    let trimmed = exe_path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let file_name = lower.rsplit(['\\', '/']).next().unwrap_or("");
    let stem = match file_name.rsplit_once('.') {
        Some((base, "exe")) => base,
        None => file_name,
        Some(_) => return false,
    };
    matches!(stem, "claude" | "claude-code")
}

/// 按具体 AI 提供方判断当前系统前台窗口是否正好是该工具，避免 A 工具在前台时误抑制 B 工具的完成提醒。
pub fn is_ai_provider_foreground(provider_id: &str) -> bool {
    #[cfg(windows)]
    {
        let Some(exe_path) = foreground_process_image_path() else {
            return false;
        };
        match provider_id.trim().to_ascii_lowercase().as_str() {
            "codex" => is_codex_desktop_process_path(&exe_path),
            "claude_code" | "claude-code" | "claude" => is_claude_process_path(&exe_path),
            _ => false,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = provider_id;
        false
    }
}

#[cfg(windows)]
fn foreground_process_image_path() -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let query_res = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        if query_res.is_err() || len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// 检测当前系统前台窗口是否属于 Codex 桌面端进程，用于避免用户已在目标窗口时重复打扰。
#[cfg(windows)]
pub fn is_codex_desktop_foreground() -> bool {
    foreground_process_image_path()
        .as_deref()
        .is_some_and(is_codex_desktop_process_path)
}

/// 非 Windows 平台默认不触发桌面端前台抑制。
#[cfg(not(windows))]
pub fn is_codex_desktop_foreground() -> bool {
    false
}

#[cfg(any(windows, test))]
fn map_shell_execute_error(code: isize) -> String {
    match code {
        2 | 3 | 31 => "未找到 codex:// 协议处理程序，请确认已安装 Codex 桌面端".into(),
        _ => format!("打开会话失败（错误码 {code}）"),
    }
}

#[cfg(windows)]
struct ComStaGuard {
    should_uninit: bool,
}

#[cfg(windows)]
impl ComStaGuard {
    fn enter() -> Self {
        use windows::Win32::Foundation::{S_FALSE, S_OK};
        use windows::Win32::System::Com::{
            CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };

        let hr = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
        };
        Self {
            should_uninit: hr == S_OK || hr == S_FALSE,
        }
    }
}

#[cfg(windows)]
impl Drop for ComStaGuard {
    fn drop(&mut self) {
        use windows::Win32::System::Com::CoUninitialize;
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(windows)]
fn open_allowed_uri_blocking(uri: &str) -> Result<(), String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let _com = ComStaGuard::enter();
    let wide_uri: Vec<u16> = uri.encode_utf16().chain(std::iter::once(0)).collect();
    let hinst = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide_uri.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    let code = hinst.0 as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(map_shell_execute_error(code))
    }
}

#[cfg(not(windows))]
fn open_allowed_uri_blocking(_uri: &str) -> Result<(), String> {
    Err("当前平台暂不支持打开会话".into())
}

/// 异步跳转到允许白名单内的 AI 会话。
///
/// - 先在调用线程同步校验 `provider` 与 `thread_id`，不合法立即返回错误且不创建线程；
/// - 通过 `SHELL_OPEN` 有界通道派发后台 STA 线程执行 `ShellExecuteW`，通道满载时立即返回繁忙提示。
pub fn open_ai_session_async(
    provider: String,
    thread_id: String,
    on_done: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Result<(), String> {
    let Some(uri) = build_allowed_session_uri(&provider, &thread_id) else {
        return Err("无效的会话标识，已拒绝跳转".into());
    };
    let spawned = crate::shell::resources::SHELL_OPEN.spawn(move || {
        let result = open_allowed_uri_blocking(&uri);
        on_done(result);
    });
    if spawned.is_none() {
        return Err("跳转通道繁忙，请稍后重试".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_id_validation_accepts_safe_ids_and_rejects_traversal_or_raw_uris() {
        assert!(validate_session_thread_id(
            "0195a3b4-7c8d-7e9f-8012-3456789abcde"
        ));
        assert!(validate_session_thread_id("thread_42.v2"));
        assert!(validate_session_thread_id(&"a".repeat(128)));

        for bad in [
            "",
            "new",
            "NEW",
            "New",
            ".",
            "..",
            ".leading",
            "trailing.",
            "a..b",
            "../x",
            "a/b",
            r"a\b",
            "codex://threads/abc",
            "a?x=1",
            "a#b",
            "a:b",
            "has space",
            "ctrl\nchar",
            "ctrl\0char",
            "中文id",
        ] {
            assert!(
                !validate_session_thread_id(bad),
                "expected invalid thread_id to be rejected: {bad:?}"
            );
        }
        assert!(!validate_session_thread_id(&"a".repeat(129)));
    }

    #[test]
    fn allowed_uri_builder_is_strict_allowlist_only() {
        assert_eq!(
            build_allowed_session_uri("codex", "0195a3b4-7c8d-7e9f-8012-3456789abcde").as_deref(),
            Some("codex://threads/0195a3b4-7c8d-7e9f-8012-3456789abcde")
        );
        assert_eq!(
            build_allowed_session_uri("Codex", "thr_123").as_deref(),
            Some("codex://threads/thr_123")
        );

        assert_eq!(build_allowed_session_uri("codex", "new"), None);
        assert_eq!(
            build_allowed_session_uri("codex", "codex://threads/abc"),
            None
        );
        assert_eq!(build_allowed_session_uri("codex", "../x"), None);
        assert_eq!(build_allowed_session_uri("codex", "a/b"), None);
        assert_eq!(build_allowed_session_uri("codex", "a?x=1"), None);
        assert_eq!(build_allowed_session_uri("codex", "a#b"), None);
        assert_eq!(build_allowed_session_uri("codex", ""), None);
        assert_eq!(build_allowed_session_uri("claude_code", "thr_123"), None);
        assert_eq!(build_allowed_session_uri("https", "example.com"), None);
        assert_eq!(build_allowed_session_uri("unknown", "thr_123"), None);
    }

    #[test]
    fn codex_desktop_process_path_matches_msix_and_standalone_only() {
        assert!(is_codex_desktop_process_path(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1120.6357.0_x64__2p\app\ChatGPT.exe"
        ));
        assert!(is_codex_desktop_process_path(r"C:\Users\me\Codex.exe"));
        assert!(is_codex_desktop_process_path(
            r"D:\Apps\codex\codex.exe"
        ));

        for unrelated in [
            "",
            r"C:\Windows\notepad.exe",
            r"C:\Program Files\Google\Chrome\chrome.exe",
            r"C:\Program Files\Pawkit\pawkit.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
            r"C:\Users\me\codex-helper.exe",
            r"C:\Users\me\mycodex.exe",
        ] {
            assert!(
                !is_codex_desktop_process_path(unrelated),
                "expected unrelated path to be rejected: {unrelated:?}"
            );
        }
    }

    #[test]
    fn open_ai_session_async_rejects_invalid_inputs_synchronously() {
        let called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let called_clone = called.clone();
        let err = open_ai_session_async("codex".into(), "codex://threads/abc".into(), move |_| {
            called_clone.store(true, std::sync::atomic::Ordering::SeqCst);
        })
        .unwrap_err();
        assert!(err.contains("无效的会话标识"));
        assert!(!called.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn shell_execute_error_messages_are_user_friendly() {
        assert!(map_shell_execute_error(2).contains("codex://"));
        assert!(map_shell_execute_error(31).contains("codex://"));
        assert_eq!(map_shell_execute_error(5), "打开会话失败（错误码 5）");
    }
}
