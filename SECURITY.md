# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.2.x` | Yes |
| `0.1.x` | Security fixes only |

## Reporting a Vulnerability

If you discover a security vulnerability in **小兜 · Pawkit**, please **do not** disclose it in a public issue before a fix is available.

1. Use GitHub Security Advisories (**Security → Report a vulnerability**) on `https://github.com/ToddHu621/pawkit` to submit a private report.
2. Include the affected Pawkit version, Windows version, reproduction steps, and potential impact.
3. Maintainers aim to acknowledge reports within **72 hours** and coordinate remediation and disclosure once a fix is verified.

---

## Security Architecture & Threat Model

Pawkit is designed as a **local-first, zero-telemetry** Windows desktop client. Key security boundaries include:

### 1. Zero Telemetry & Local Diagnostics
- Pawkit does not send analytics, usage metrics, or crash reports to any remote server.
- Crash and startup diagnostics are written strictly to `%APPDATA%\Pawkit\diagnostics\` on the local machine for user inspection.

### 2. Credential Isolation (Windows Credential Manager)
- Mail IMAP authorization codes (`Pawkit.Mail`), CalDAV passwords (`Pawkit.Calendar`), and AI Quota API keys / cookies (`Pawkit.AiQuota`) are stored exclusively in **Windows Credential Manager** (DPAPI-protected per-user vault; legacy `Peeko.*` entries are transparently migrated on first read).
- Secrets are never written to `settings.json`, `daily-state.json`, or cache files.
- Authenticated AI quota probes disable automatic HTTP redirects to prevent `Authorization` or `Cookie` header leakage across origins.

### 3. Read-Only Local Monitoring & Opt-In Hooks
- **Messenger alerts** (`plugins/messenger`) use two strictly read-only local paths and never read or store chat content, window DOMs, or message bodies:
  - **Primary path (all supported chat apps)**: observes taskbar window flashing via `RegisterShellHookWindow` only.
  - **Optional QQ Windows notification path** (`plugins/messenger/src/qq_toasts.rs`): active only when the user enables QQ alerts and grants Windows Notification Access (`UserNotificationListener`). It reads OS toast metadata (`Id`, `CreationTime`, and `AppUserModelId`) to detect new QQ notifications while QQ is minimized to the tray. When a Windows desktop toast omits `AppUserModelId`, `qq_toasts.rs` performs a read-only lookup (`SQLITE_OPEN_READONLY`) against local `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db` strictly to match that toast's source app identifier (`NotificationHandler.PrimaryId`), never reading or storing message body content. Users can decline or revoke Windows Notification Access or disable QQ alerts / the Messenger plugin at any time.
- **Local AI CLI / Session monitors** (`plugins/ai-quota`, `plugins/ai-sessions`) perform strictly read-only inspection of local CLI metadata, JSONL logs, and SQLite databases (via Windows built-in `winsqlite3.dll` with `SQLITE_OPEN_READONLY`) without modifying credentials or triggering OAuth token refreshes. When Windows Notification Access is granted and `ai-sessions` is enabled, `wpn_toasts.rs` optionally reads toast metadata for supported AI coding apps to surface real-time status transitions without replaying historical notifications.
- **Optional AI Hook Installer** (`plugins/ai-sessions/src/hook_installer.rs`) is strictly opt-in and only runs when the user explicitly clicks install/reinstall/remove in Settings. Before modifying any supported AI tool's local configuration, Pawkit writes a timestamped backup (`<config>.pawkit-backup.<unix>`), preserves all existing user hooks, atomically writes the updated config, and forwards normalized lifecycle events strictly to local loopback Notice API (`127.0.0.1`). Session deep links enforce a strict allowlist (`codex://threads/<thread_id>`) and never forward arbitrary URIs.
- **Built-in Toolbox & WASAPI Audio Mixer** (`apps/desktop/src/assist/audio_mixer.rs`, `toolbox_data.rs`) operate 100% locally with zero network requests; toolbox state is persisted atomically to `%APPDATA%\Pawkit\toolbox.json`.
- **Safe Clipboard** (`plugins/safe-clipboard`) filters entries from known password managers and sensitive patterns; captured OTP codes auto-mask after 60 seconds.

### 4. Local Notice API (`127.0.0.1`)
- The local TCP Notice API is **disabled by default** (`notice_api_enabled: false`).
- When enabled, it binds strictly to loopback `127.0.0.1` (default port `47921`) and requires a locally generated random bearer token for every request. Tokens can be rotated anytime from **Settings → 本机通知接口**.
- Do not forward or expose the Notice API port across a network or reverse proxy.

### 5. External Process Plugins (Opt-In)
- External plugins placed in `%APPDATA%\Pawkit\plugins\` execute as child processes under the current Windows user account, constrained by Win32 Job Objects and per-invocation timeouts, communicating via single-line UTF-8 JSON over `stdin`/`stdout`.
- Because external plugins run with your user privileges, only install external plugins from sources you trust and review their `plugin.json` and entry scripts before enabling them.
