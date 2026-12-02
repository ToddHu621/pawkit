//! AI 会话安全跳转、智能窗口聚焦与多平台前台抑制辅助：
//! - 严格白名单构造 `codex://threads/<thread_id>`，绝不接受或透传任意原始 URI；
//! - 通过有界 `SHELL_OPEN` 后台通道在 STA COM 套间中调用 `ShellExecuteExW` 并校验返回码；
//! - 为无专用协议的主流桌面/IDE/CLI AI 工具提供安全 Win32 窗口匹配与置前聚焦；
//! - 读取前台窗口进程路径，用于在目标 AI 工具已位于前台时抑制重复弹窗提醒。

use pawkit_plugin_ai_sessions::AgentProvider;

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

fn exe_stem_lower(exe_path: &str) -> Option<String> {
    let trimmed = exe_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let file_name = lower.rsplit(['\\', '/']).next().unwrap_or("");
    let stem = match file_name.rsplit_once('.') {
        Some((base, "exe")) => base,
        None => file_name,
        Some(_) => return None,
    };
    (!stem.is_empty()).then(|| stem.to_string())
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
    exe_stem_lower(&lower).as_deref() == Some("codex")
}

/// 判断给定可执行文件路径是否属于 Claude Code / Claude 桌面客户端进程（纯函数，便于跨平台单测）。
pub fn is_claude_process_path(exe_path: &str) -> bool {
    matches!(
        exe_stem_lower(exe_path).as_deref(),
        Some("claude" | "claude-code")
    )
}

/// 按具体 AI 提供方判断给定可执行文件路径是否匹配其客户端进程（纯函数，便于跨平台单元测试）。
pub fn is_provider_process_path(provider_id: &str, exe_path: &str) -> bool {
    let prov = match AgentProvider::from_id_str(provider_id) {
        Some(p) => p,
        None => return false,
    };
    if prov == AgentProvider::Codex {
        return is_codex_desktop_process_path(exe_path);
    }
    let Some(stem) = exe_stem_lower(exe_path) else {
        return false;
    };
    match prov {
        AgentProvider::Codex => is_codex_desktop_process_path(exe_path),
        AgentProvider::ClaudeCode => matches!(stem.as_str(), "claude" | "claude-code"),
        AgentProvider::Antigravity => matches!(stem.as_str(), "antigravity" | "antigravity ide"),
        AgentProvider::WorkBuddy => matches!(stem.as_str(), "workbuddy" | "codebuddy"),
        AgentProvider::CursorAgent => matches!(stem.as_str(), "cursor" | "grok bot"),
        AgentProvider::Kiro => stem == "kiro",
        AgentProvider::Windsurf => stem == "windsurf",
        AgentProvider::Trae => matches!(stem.as_str(), "trae" | "trae cn"),
        AgentProvider::OpenCode => stem == "opencode",
        AgentProvider::Cline => stem == "cline",
        AgentProvider::GeminiCli
        | AgentProvider::KimiCli
        | AgentProvider::QwenCode
        | AgentProvider::Custom => false,
    }
}

fn is_terminal_emulator_stem(stem: &str) -> bool {
    matches!(
        stem,
        "windowsterminal" | "wt" | "wezterm-gui" | "alacritty"
    )
}

fn is_cli_terminal_host_path(exe_path: &str) -> bool {
    exe_stem_lower(exe_path)
        .as_deref()
        .is_some_and(|stem| is_terminal_emulator_stem(stem) || matches!(stem, "code" | "code - insiders"))
}

fn is_cli_capable_provider(provider: AgentProvider) -> bool {
    matches!(
        provider,
        AgentProvider::ClaudeCode
            | AgentProvider::OpenCode
            | AgentProvider::GeminiCli
            | AgentProvider::KimiCli
            | AgentProvider::QwenCode
    )
}

fn is_multi_workspace_ide(provider: AgentProvider, exe_stem: Option<&str>) -> bool {
    matches!(
        provider,
        AgentProvider::Antigravity
            | AgentProvider::CursorAgent
            | AgentProvider::Kiro
            | AgentProvider::Windsurf
            | AgentProvider::Trae
            | AgentProvider::WorkBuddy
    ) || matches!(exe_stem, Some("code" | "code - insiders"))
}

fn workspace_basename_from_cwd(cwd: Option<&str>) -> Option<String> {
    let raw = cwd?.trim().trim_end_matches(['\\', '/']);
    let name = raw.rsplit(['\\', '/']).find(|seg| !seg.is_empty())?;
    (!name.is_empty()).then(|| name.to_string())
}

fn resolve_workspace_folder_ge3(project_name: Option<&str>, cwd: Option<&str>) -> Option<String> {
    if let Some(proj) = project_name.map(str::trim).filter(|s| s.chars().count() >= 3) {
        return Some(proj.to_string());
    }
    workspace_basename_from_cwd(cwd).filter(|s| s.chars().count() >= 3)
}

/// 判断窗口标题是否匹配工作区目录名：
/// - 目录名 `>= 3` 个字符时，大小写不敏感子串匹配；
/// - 目录名仅 `1..=2` 个字符（如 `"ui"`）时，必须精确命中 `" - <folder> - "` 标题分段（或以 `"<folder> - "` 开头），避免误匹配 `"build"`。
fn window_title_matches_folder(window_title: &str, folder: &str) -> bool {
    let folder = folder.trim();
    let char_count = folder.chars().count();
    if char_count == 0 {
        return false;
    }
    let title_lower = window_title.to_lowercase();
    let folder_lower = folder.to_lowercase();
    if char_count >= 3 {
        title_lower.contains(&folder_lower)
    } else {
        let mid_seg = format!(" - {folder_lower} - ");
        let start_seg = format!("{folder_lower} - ");
        title_lower.contains(&mid_seg) || title_lower.starts_with(&start_seg)
    }
}

/// 为候选窗口打分（纯函数，便于跨平台单测）：
/// - `+10` 精确匹配目标 AI 工具进程；
/// - `+5` 窗口标题包含工作区目录名（来自 `cwd`）；
/// - `+2` 窗口标题包含会话标题；
/// - 对于 CLI 工具（如 Claude Code / OpenCode / Gemini CLI 等）及 VS Code 内的 Cline，兼容匹配包含工作区目录名或工具名的终端/VSCode 窗口。
pub(crate) fn score_window_candidate(
    provider: AgentProvider,
    exe_path: &str,
    window_title: &str,
    workspace_folder: Option<&str>,
    session_title: Option<&str>,
) -> i32 {
    let stem = exe_stem_lower(exe_path);
    let exact_exe = is_provider_process_path(provider.id_str(), exe_path);
    let cli_host =
        !exact_exe && is_cli_capable_provider(provider) && is_cli_terminal_host_path(exe_path);
    let cline_vscode_host = !exact_exe
        && provider == AgentProvider::Cline
        && matches!(stem.as_deref(), Some("code" | "code - insiders"));

    let title_lower = window_title.to_lowercase();
    let folder_hit = workspace_folder
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .is_some_and(|f| window_title_matches_folder(window_title, f));
    let title_hit = session_title
        .map(str::trim)
        .filter(|t| t.chars().count() >= 3)
        .is_some_and(|t| title_lower.contains(&t.to_lowercase()));
    let provider_hint_hit = if cli_host {
        match provider {
            AgentProvider::ClaudeCode => title_lower.contains("claude"),
            AgentProvider::OpenCode => title_lower.contains("opencode"),
            AgentProvider::GeminiCli => title_lower.contains("gemini"),
            AgentProvider::KimiCli => title_lower.contains("kimi"),
            AgentProvider::QwenCode => title_lower.contains("qwen"),
            _ => false,
        }
    } else if cline_vscode_host {
        title_lower.contains("cline")
    } else {
        false
    };

    if !exact_exe && !((cli_host || cline_vscode_host) && (folder_hit || provider_hint_hit)) {
        return 0;
    }

    let mut score = if exact_exe { 10 } else { 2 };
    if folder_hit {
        score += 5;
    }
    if title_hit {
        score += 2;
    }
    if provider_hint_hit {
        score += 3;
    }
    score
}

/// 纯函数：结合前台进程路径、前台窗口标题与会话工作区判断目标 AI 会话是否正位于前台。
pub(crate) fn matches_foreground_session(
    provider_id: &str,
    exe_path: &str,
    window_title: &str,
    project_name: Option<&str>,
    cwd: Option<&str>,
) -> bool {
    let Some(prov) = AgentProvider::from_id_str(provider_id) else {
        return false;
    };
    let stem = exe_stem_lower(exe_path);
    let ws_folder = resolve_workspace_folder_ge3(project_name, cwd);
    let title_lower = window_title.to_lowercase();

    if prov == AgentProvider::Cline {
        if stem.as_deref() == Some("cline") {
            return true;
        }
        if matches!(stem.as_deref(), Some("code" | "code - insiders")) {
            return ws_folder
                .as_deref()
                .is_some_and(|ws| title_lower.contains(&ws.to_lowercase()));
        }
        return false;
    }

    let exact_exe = is_provider_process_path(provider_id, exe_path);
    if !exact_exe {
        if is_cli_capable_provider(prov)
            && stem.as_deref().is_some_and(is_terminal_emulator_stem)
        {
            return ws_folder
                .as_deref()
                .is_some_and(|ws| title_lower.contains(&ws.to_lowercase()));
        }
        return false;
    }

    // 多窗口 IDE 工作区隔离：若已知工作区名（>= 3 字符）且前台标题带 `" - "` 分段但未包含该工作区名，绝不跨窗口误抑制提醒。
    if is_multi_workspace_ide(prov, stem.as_deref()) {
        if let Some(ws) = ws_folder.as_deref() {
            if window_title.contains(" - ") && !title_lower.contains(&ws.to_lowercase()) {
                return false;
            }
        }
    }

    true
}

/// 结合工作区上下文判断目标 AI 会话窗口是否正处于系统前台（用于精准前台提醒抑制）。
pub fn is_ai_session_foreground(
    provider_id: &str,
    project_name: Option<&str>,
    cwd: Option<&str>,
) -> bool {
    #[cfg(windows)]
    {
        let Some((exe_path, window_title)) = foreground_process_and_title() else {
            return false;
        };
        matches_foreground_session(provider_id, &exe_path, &window_title, project_name, cwd)
    }
    #[cfg(not(windows))]
    {
        let _ = (provider_id, project_name, cwd);
        false
    }
}

/// 按具体 AI 提供方判断当前系统前台窗口是否正好是该工具（兼容旧无上下文调用）。
pub fn is_ai_provider_foreground(provider_id: &str) -> bool {
    is_ai_session_foreground(provider_id, None, None)
}

#[cfg(windows)]
fn process_image_path_for_pid(pid: u32) -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 || pid == std::process::id() {
        return None;
    }
    unsafe {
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

#[cfg(windows)]
fn foreground_process_and_title() -> Option<(String, String)> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let exe_path = process_image_path_for_pid(pid)?;
        let mut title_buf = [0u16; 512];
        let title_len = GetWindowTextW(hwnd, &mut title_buf).max(0) as usize;
        let win_title = String::from_utf16_lossy(&title_buf[..title_len]);
        Some((exe_path, win_title))
    }
}

#[cfg(windows)]
fn foreground_process_image_path() -> Option<String> {
    foreground_process_and_title().map(|(exe, _)| exe)
}

#[cfg(windows)]
fn focus_ai_provider_window_blocking(
    provider: AgentProvider,
    cwd: Option<&str>,
    title: Option<&str>,
) -> Result<(), String> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        VK_MENU,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindow,
        GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic,
        IsWindowVisible, SetForegroundWindow, SetWindowPos, ShowWindowAsync, SwitchToThisWindow,
        GWL_EXSTYLE, GW_OWNER, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, SWP_ASYNCWINDOWPOS,
        SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    };

    struct SearchCtx<'a> {
        provider: AgentProvider,
        workspace_folder: Option<String>,
        session_title: Option<&'a str>,
        best: Option<(i32, HWND, u32)>,
        saw_hung_candidate: bool,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut SearchCtx<'_>);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
        if !owner.0.is_null() {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Some(exe_path) = process_image_path_for_pid(pid) else {
            return BOOL(1);
        };

        let mut title_buf = [0u16; 512];
        let title_len = GetWindowTextW(hwnd, &mut title_buf).max(0) as usize;
        let win_title = String::from_utf16_lossy(&title_buf[..title_len]);

        let score = score_window_candidate(
            ctx.provider,
            &exe_path,
            &win_title,
            ctx.workspace_folder.as_deref(),
            ctx.session_title,
        );
        if score > 0 {
            if IsHungAppWindow(hwnd).as_bool() {
                ctx.saw_hung_candidate = true;
            } else if ctx.best.is_none_or(|(best_score, _, _)| score > best_score) {
                ctx.best = Some((score, hwnd, pid));
            }
        }
        BOOL(1)
    }

    let mut search = SearchCtx {
        provider,
        workspace_folder: workspace_basename_from_cwd(cwd),
        session_title: title,
        best: None,
        saw_hung_candidate: false,
    };

    unsafe {
        let _ = EnumWindows(
            Some(enum_cb),
            LPARAM((&mut search as *mut SearchCtx<'_>) as isize),
        );
    }

    let Some((_, target, target_pid)) = search.best else {
        if search.saw_hung_candidate {
            return Err(format!("{} 窗口未响应，请稍后手动切换", provider.label()));
        }
        return Err(format!("未找到已打开的 {} 窗口", provider.label()));
    };

    unsafe {
        // 先检查目标窗口是否无响应，且全程仅用非阻塞 ShowWindowAsync，绝不因目标 Electron 卡死而挂起 SHELL_OPEN。
        if IsHungAppWindow(target).as_bool() {
            return Err(format!("{} 窗口未响应，请稍后手动切换", provider.label()));
        }
        let orig_ex_style = GetWindowLongW(target, GWL_EXSTYLE) as u32;
        let was_iconic = IsIconic(target).as_bool();
        if was_iconic {
            let _ = ShowWindowAsync(target, SW_RESTORE);
        }
        if target_pid != 0 {
            let _ = AllowSetForegroundWindow(target_pid);
        }
        if SetForegroundWindow(target).as_bool() && GetForegroundWindow() == target {
            return Ok(());
        }
        if was_iconic {
            std::thread::sleep(std::time::Duration::from_millis(45));
            if IsHungAppWindow(target).as_bool() {
                return Err(format!("{} 窗口未响应，请稍后手动切换", provider.label()));
            }
            if SetForegroundWindow(target).as_bool() && GetForegroundWindow() == target {
                return Ok(());
            }
        }

        // 小兜自身窗口带 WS_EX_NOACTIVATE，非前台进程直接调 SetForegroundWindow 常被系统前台锁拦截：
        // 1) 借用当前前台线程输入队列置前；
        let fg = GetForegroundWindow();
        if !fg.0.is_null() && !IsHungAppWindow(fg).as_bool() {
            let fg_tid = GetWindowThreadProcessId(fg, None);
            let cur_tid = GetCurrentThreadId();
            if fg_tid != 0 && fg_tid != cur_tid {
                let attached = AttachThreadInput(cur_tid, fg_tid, true).as_bool();
                let _ = BringWindowToTop(target);
                let _ = SetForegroundWindow(target);
                SwitchToThisWindow(target, true);
                if attached {
                    let _ = AttachThreadInput(cur_tid, fg_tid, false);
                }
                if GetForegroundWindow() == target {
                    return Ok(());
                }
            }
        }

        // 2) 若仍被前台锁拦截且用户物理未按住 Alt，发送无害 VK_MENU KEYUP 解锁当前线程前台切换权限；
        if (GetAsyncKeyState(i32::from(VK_MENU.0)) as u16 & 0x8000) == 0 {
            let unlock_input = [INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_MENU,
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }];
            let _ = SendInput(&unlock_input, std::mem::size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(target);
            SwitchToThisWindow(target, true);
            if GetForegroundWindow() == target {
                return Ok(());
            }
        }

        // 3) 异步 Topmost 弹跳兜底确保窗口浮出到最上层并获取焦点。
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_ASYNCWINDOWPOS;
        let _ = SetWindowPos(target, HWND_TOPMOST, 0, 0, 0, 0, flags);
        if (orig_ex_style & WS_EX_TOPMOST.0) == 0 {
            let _ = SetWindowPos(target, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
        }
        let _ = SetWindowPos(
            target,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS,
        );
        let _ = SetForegroundWindow(target);
        SwitchToThisWindow(target, true);
        let _ = GetForegroundWindow() == target;
    }

    Ok(())
}

#[cfg(not(windows))]
fn focus_ai_provider_window_blocking(
    provider: AgentProvider,
    _cwd: Option<&str>,
    _title: Option<&str>,
) -> Result<(), String> {
    Err(format!("当前平台暂不支持自动聚焦 {} 窗口", provider.label()))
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
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let _com = ComStaGuard::enter();
    let wide_uri: Vec<u16> = uri.encode_utf16().chain(std::iter::once(0)).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: PCWSTR(wide_uri.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => Ok(()),
        Err(err) => {
            let hinst_code = info.hInstApp.0 as isize;
            let code = if (1..=32).contains(&hinst_code) {
                hinst_code
            } else {
                let win32 = (err.code().0 as u32) & 0xFFFF;
                if win32 != 0 {
                    win32 as isize
                } else {
                    hinst_code
                }
            };
            Err(map_shell_execute_error(code))
        }
    }
}

#[cfg(not(windows))]
fn open_allowed_uri_blocking(_uri: &str) -> Result<(), String> {
    Err("当前平台暂不支持打开会话".into())
}

/// 异步跳转到允许白名单内的 AI 会话或按工作区上下文智能置前对应 AI 工具窗口。
///
/// - 先在调用线程同步校验 `provider` 与 `thread_id`，不合法立即返回错误且不创建线程；
/// - Codex 走严格白名单 `codex://threads/<thread_id>` 深度链接；
/// - 其余支持窗口聚焦的桌面/IDE/CLI AI 工具走安全 Win32 `EnumWindows` 匹配与置前聚焦；
/// - 全部通过 `SHELL_OPEN` 有界通道在后台执行，通道满载时立即返回繁忙提示。
pub fn open_ai_session_with_context_async(
    provider: String,
    thread_id: String,
    cwd: Option<String>,
    title: Option<String>,
    on_done: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Result<(), String> {
    if provider.eq_ignore_ascii_case("codex") {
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
        return Ok(());
    }

    if !validate_session_thread_id(&thread_id) {
        return Err("无效的会话标识，已拒绝跳转".into());
    }
    let Some(agent_provider) = AgentProvider::from_id_str(&provider) else {
        return Err("无效的会话标识，已拒绝跳转".into());
    };
    if !agent_provider.supports_window_focus() {
        return Err(format!("{} 暂不支持直接切换窗口", agent_provider.label()));
    }
    let spawned = crate::shell::resources::SHELL_OPEN.spawn(move || {
        let result =
            focus_ai_provider_window_blocking(agent_provider, cwd.as_deref(), title.as_deref());
        on_done(result);
    });
    if spawned.is_none() {
        return Err("跳转通道繁忙，请稍后重试".into());
    }
    Ok(())
}

/// 异步跳转到允许白名单内的 AI 会话（兼容旧调用签名，委派至 `open_ai_session_with_context_async`）。
pub fn open_ai_session_async(
    provider: String,
    thread_id: String,
    on_done: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Result<(), String> {
    open_ai_session_with_context_async(provider, thread_id, None, None, on_done)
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

    #[test]
    fn mainstream_provider_process_paths_and_window_scoring_work() {
        let positive = [
            ("antigravity", r"C:\Users\me\AppData\Local\Programs\antigravity\Antigravity.exe"),
            ("agy", r"D:\IDE\Antigravity IDE.exe"),
            ("work_buddy", r"C:\Users\me\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe"),
            ("codebuddy", r"C:\Apps\CodeBuddy.exe"),
            ("cursor_agent", r"C:\Users\me\AppData\Local\Programs\cursor\Cursor.exe"),
            ("cursor", r"D:\Tools\Grok Bot.exe"),
            ("kiro", r"C:\Users\me\AppData\Local\Programs\Kiro\Kiro.exe"),
            ("windsurf", r"C:\Users\me\AppData\Local\Programs\Windsurf\Windsurf.exe"),
            ("trae", r"C:\Users\me\AppData\Local\Programs\Trae\Trae.exe"),
            ("open_code", r"C:\Tools\opencode.exe"),
            ("cline", r"C:\Tools\cline.exe"),
            ("claude_code", r"C:\Users\me\AppData\Local\AnthropicClaude\claude.exe"),
        ];
        for (prov, path) in positive {
            assert!(
                is_provider_process_path(prov, path),
                "expected {prov} to match {path}"
            );
        }
        assert!(!is_provider_process_path("antigravity", r"C:\Windows\notepad.exe"));
        assert!(!is_provider_process_path("work_buddy", r"C:\Apps\Cursor.exe"));
        assert!(!is_provider_process_path("unknown", r"C:\Apps\Antigravity.exe"));
        // Cline must NOT unconditionally match Cursor/Kiro/Windsurf/Trae/Code without workspace context
        for non_cline_ide in [
            r"C:\Apps\Cursor.exe",
            r"C:\Apps\Kiro.exe",
            r"C:\Apps\Windsurf.exe",
            r"C:\Apps\Trae.exe",
            r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code\Code.exe",
        ] {
            assert!(
                !is_provider_process_path("cline", non_cline_ide),
                "cline should not unconditionally match {non_cline_ide}"
            );
        }

        // Exact provider + matching workspace folder beats exact provider alone
        let s_exact_with_ws = score_window_candidate(
            AgentProvider::Antigravity,
            r"C:\Apps\Antigravity.exe",
            "pawkit - Antigravity",
            Some("pawkit"),
            Some("重构提醒"),
        );
        let s_exact_other_ws = score_window_candidate(
            AgentProvider::Antigravity,
            r"C:\Apps\Antigravity.exe",
            "other-repo - Antigravity",
            Some("pawkit"),
            Some("重构提醒"),
        );
        assert_eq!(s_exact_with_ws, 15);
        assert_eq!(s_exact_other_ws, 10);
        assert!(s_exact_with_ws > s_exact_other_ws);

        // 2-char folder names like "ui" must NOT false-match "build", only exact " - ui - " / "ui - " segments
        assert_eq!(
            score_window_candidate(
                AgentProvider::Antigravity,
                r"C:\Apps\Antigravity.exe",
                "main.rs - build - Antigravity",
                Some("ui"),
                None,
            ),
            10
        );
        assert_eq!(
            score_window_candidate(
                AgentProvider::Antigravity,
                r"C:\Apps\Antigravity.exe",
                "main.rs - ui - Antigravity",
                Some("ui"),
                None,
            ),
            15
        );

        // CLI tool inside WindowsTerminal matches workspace folder, ignores unrelated terminal
        let s_cli_ws = score_window_candidate(
            AgentProvider::ClaudeCode,
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\WindowsTerminal.exe",
            "Claude — pawkit",
            Some("pawkit"),
            None,
        );
        let s_cli_unrelated = score_window_candidate(
            AgentProvider::ClaudeCode,
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal\WindowsTerminal.exe",
            "PowerShell 7",
            Some("pawkit"),
            None,
        );
        assert!(s_cli_ws > 0);
        assert_eq!(s_cli_unrelated, 0);
    }

    #[test]
    fn workspace_aware_foreground_suppression_isolates_multi_window_ides_and_terminals() {
        // Multi-window IDE guard: working in alpha-repo does NOT suppress pawkit notifications
        assert!(!matches_foreground_session(
            "antigravity",
            r"C:\Apps\Antigravity.exe",
            "foo.rs - alpha-repo - Antigravity",
            Some("pawkit"),
            Some(r"D:\idea\pawkit"),
        ));
        assert!(matches_foreground_session(
            "antigravity",
            r"C:\Apps\Antigravity.exe",
            "foo.rs - pawkit - Antigravity",
            Some("pawkit"),
            Some(r"D:\idea\pawkit"),
        ));

        // Cline only matches cline.exe OR Code.exe when workspace folder (>= 3 chars) matches title
        assert!(!matches_foreground_session(
            "cline",
            r"C:\Apps\Cursor.exe",
            "foo.rs - pawkit - Cursor",
            Some("pawkit"),
            None,
        ));
        assert!(!matches_foreground_session(
            "cline",
            r"C:\Apps\Code.exe",
            "foo.rs - alpha-repo - Visual Studio Code",
            Some("pawkit"),
            None,
        ));
        assert!(matches_foreground_session(
            "cline",
            r"C:\Apps\Code.exe",
            "foo.rs - pawkit - Visual Studio Code",
            Some("pawkit"),
            None,
        ));

        // CLI agents in wt/wezterm/alacritty match ONLY when workspace folder (>= 3 chars) matches title
        assert!(matches_foreground_session(
            "gemini_cli",
            r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\wt.exe",
            "pwsh - pawkit",
            None,
            Some(r"D:\idea\pawkit"),
        ));
        assert!(!matches_foreground_session(
            "gemini_cli",
            r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\wt.exe",
            "pwsh - other_repo",
            None,
            Some(r"D:\idea\pawkit"),
        ));
        assert!(!matches_foreground_session(
            "gemini_cli",
            r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\wt.exe",
            "pwsh - ui",
            Some("ui"),
            None,
        ));
    }
}
