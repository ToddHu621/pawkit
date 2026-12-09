//! 设置中心「办公工具 → AI 额度」配置面板：
//! - 一键免打扰识别本机 CLI / 客户端（Codex / Claude / Kimi Code / Kiro / OpenCode）
//! - 事务化异步「验证并连接」（支持随时取消，验证通过后注入实时快照并写入 Windows 凭据库 `Pawkit.AiQuota`）
//! - 支持已连接账号内联编辑（修改备注、站点区域、基准金额、轮换 API Key）、排序与安全移除。

use super::*;
use crate::assist::ai_quota::{
    delete_ai_secret, discover_local_accounts, format_compact_tokens, format_money,
    generate_unique_id, normalize_relay_site_url, save_ai_secret_for_provider,
    spawn_verify_account, validate_provider_secret, AiAccent, AiAccount, AiAccountSnapshot,
    AiAccountStatus, AiDisplayMode, AiProvider, AiRegion, RelayFlavor,
};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

fn ai_provider_label(loc: AppLocale, p: AiProvider) -> &'static str {
    if !loc.is_english() {
        return p.label();
    }
    match p {
        AiProvider::Glm => "Zhipu GLM",
        AiProvider::Moonshot => "Moonshot",
        AiProvider::GeminiWeb => "Gemini Web",
        AiProvider::Doubao => "Doubao",
        AiProvider::Relay => "AI Relay",
        _ => p.label(),
    }
}

fn ai_provider_picker_label(loc: AppLocale, p: AiProvider) -> &'static str {
    if !loc.is_english() {
        return p.picker_label();
    }
    match p {
        AiProvider::Codex => "Codex (Local CLI)",
        AiProvider::Claude => "Claude (Local Cache + Token)",
        AiProvider::KimiCode => "Kimi Code (Local CLI)",
        AiProvider::Kiro => "Kiro (Local IDE)",
        AiProvider::OpenCodeLocal => "OpenCode (Local CLI)",
        AiProvider::WorkBuddy => "WorkBuddy (Local / Token)",
        AiProvider::Antigravity => "Antigravity CLI (Local CLI)",
        AiProvider::DeepSeek => "DeepSeek (API Balance)",
        AiProvider::Glm => "Zhipu GLM / Z.ai (Plan)",
        AiProvider::MiniMax => "MiniMax (Token Plan)",
        AiProvider::Moonshot => "Moonshot Kimi (API Balance)",
        AiProvider::OpenRouter => "OpenRouter (Credits)",
        AiProvider::OpenCodeGo => "OpenCode Go (API Key)",
        AiProvider::CursorGrok => "Cursor / Grok Bot (Weekly Quota)",
        AiProvider::GeminiWeb => "Gemini Web (Cookie)",
        AiProvider::Doubao => "Doubao (Web Cookie)",
        AiProvider::Relay => "AI Relay (New API / Sub2API / One API)",
    }
}

fn ai_provider_setup_hint(loc: AppLocale, p: AiProvider) -> &'static str {
    if !loc.is_english() {
        return p.setup_hint();
    }
    match p {
        AiProvider::Codex => "Reads ~/.codex/auth.json and session token stats in read-only mode without modifying login state.",
        AiProvider::Claude => "Reads local Claude Desktop disk cache (Cache_Data) and ~/.claude session tokens offline with zero network calls.",
        AiProvider::KimiCode => "Reads ~/.kimi-code or ~/.kimi credentials in read-only mode to check plan quota windows.",
        AiProvider::Kiro => "Reads ~/.aws/sso/cache/kiro-auth-token.json in read-only mode for available credits and bonus quota.",
        AiProvider::OpenCodeLocal => "Reads ~/.local/share/opencode/auth.json in read-only mode to check Go plan windows.",
        AiProvider::WorkBuddy => "Auto-detects local WorkBuddy login, or paste an optional Bearer / Cookie to query remaining points.",
        AiProvider::Antigravity => "Auto-detects local agy / antigravity CLI to read model quota windows and remaining credits.",
        AiProvider::DeepSeek => "Enter your DeepSeek API Key (stored encrypted in Windows Credential Manager).",
        AiProvider::Glm => "Enter your Zhipu (China) or Z.ai (Global) API Key to track Coding Plan windows and calls.",
        AiProvider::MiniMax => "Enter your MiniMax Token Plan API Key to track remaining cycle quota.",
        AiProvider::Moonshot => "Enter your Moonshot API Key to view available cash and voucher balance.",
        AiProvider::OpenRouter => "Enter your OpenRouter API Key to sync total Credits and daily/monthly spend.",
        AiProvider::OpenCodeGo => "Enter your OpenCode Go API Key to monitor 5-hour and weekly rolling quotas.",
        AiProvider::CursorGrok => "Enter a Cursor / Grok Bot Bearer Token (leave blank to read local sand-secrets.json) for weekly quota.",
        AiProvider::GeminiWeb => "Paste a gemini.google.com Google Cookie header (optionally set email for authuser) to track 5h & weekly limits.",
        AiProvider::Doubao => "Paste a doubao.com Cookie header with sessionid to track 5h, weekly, and membership limits.",
        AiProvider::Relay => "Enter the relay base URL (e.g., https://api.example.com) and token; auto-detects New API / Sub2API / One API.",
    }
}

fn ai_provider_secret_label(loc: AppLocale, p: AiProvider) -> &'static str {
    if !loc.is_english() {
        return p.secret_field_label();
    }
    match p {
        AiProvider::GeminiWeb => "Google Cookie",
        AiProvider::Doubao => "Doubao Cookie",
        AiProvider::CursorGrok => "Bearer Token (opt)",
        AiProvider::WorkBuddy => "Bearer / Cookie (opt)",
        _ => "API Key / Token",
    }
}

fn ai_provider_secret_hint(loc: AppLocale, p: AiProvider) -> &'static str {
    if !loc.is_english() {
        return p.secret_field_hint();
    }
    match p {
        AiProvider::CursorGrok => "Leave blank to auto-detect local Grok Bot, or paste Bearer Token",
        AiProvider::WorkBuddy => "Leave blank to auto-detect local client, or paste Bearer/Cookie",
        _ => p.secret_field_hint(),
    }
}

fn ai_provider_missing_secret(loc: AppLocale, p: AiProvider) -> &'static str {
    if !loc.is_english() {
        return p.missing_secret_message();
    }
    match p {
        AiProvider::GeminiWeb => "Please enter a valid Google Cookie header",
        AiProvider::Doubao => "Please enter a Doubao Cookie header containing sessionid",
        AiProvider::CursorGrok => "Please enter a Cursor / Grok Bot Bearer Token",
        _ => "Please enter an API Key",
    }
}

fn ai_accent_label(loc: AppLocale, accent: AiAccent) -> &'static str {
    if !loc.is_english() {
        return accent.label();
    }
    match accent {
        AiAccent::Brand => "Brand Default",
        AiAccent::Violet => "Violet",
        AiAccent::Orange => "Orange",
        AiAccent::Blue => "Blue",
        AiAccent::Cyan => "Cyan",
        AiAccent::Pink => "Pink",
        AiAccent::Gold => "Gold",
        AiAccent::Green => "Green",
    }
}

pub(crate) struct AiQuotaDraftState {
    pub composer_open: bool,
    pub editing_account_id: Option<String>,
    pub provider: AiProvider,
    pub alias: String,
    pub accent: AiAccent,
    pub region: AiRegion,
    pub relay_flavor: RelayFlavor,
    pub site_url: String,
    pub allow_http: bool,
    pub api_key: String,
    pub show_api_key: bool,
    pub target_balance: i32,
    pub relay_advanced_open: bool,
    pub accent_expanded_id: Option<String>,
    pub verify_rx: Option<Receiver<Result<(AiAccountSnapshot, u64), String>>>,
    pub verify_cancel: Option<Arc<AtomicBool>>,
    pub pending_account: Option<(AiAccount, Option<String>, bool /* is_edit */)>,
    pub feedback: Option<(bool, String)>,
}

impl Default for AiQuotaDraftState {
    fn default() -> Self {
        Self {
            composer_open: false,
            editing_account_id: None,
            provider: AiProvider::DeepSeek,
            alias: String::new(),
            accent: AiAccent::Brand,
            region: AiRegion::Cn,
            relay_flavor: RelayFlavor::Auto,
            site_url: String::new(),
            allow_http: false,
            api_key: String::new(),
            show_api_key: false,
            target_balance: 100,
            relay_advanced_open: false,
            accent_expanded_id: None,
            verify_rx: None,
            verify_cancel: None,
            pending_account: None,
            feedback: None,
        }
    }
}

impl AiQuotaDraftState {
    pub fn cancel_in_flight_verify(&mut self) {
        if let Some(cancel) = self.verify_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.verify_rx = None;
        self.pending_account = None;
    }

    pub(super) fn close_composer(&mut self) {
        self.cancel_in_flight_verify();
        self.composer_open = false;
        self.editing_account_id = None;
        self.api_key.clear();
        self.show_api_key = false;
    }

    fn reset_inputs_for_provider(&mut self, p: AiProvider) {
        self.cancel_in_flight_verify();
        let expanded = self.accent_expanded_id.clone();
        *self = Self {
            composer_open: true,
            provider: p,
            target_balance: if p == AiProvider::WorkBuddy { 1000 } else { 100 },
            accent_expanded_id: expanded,
            ..Self::default()
        };
    }

    fn start_editing(&mut self, acc: &AiAccount) {
        self.cancel_in_flight_verify();
        self.composer_open = true;
        self.editing_account_id = Some(acc.id.clone());
        self.provider = acc.provider;
        self.alias = acc.alias.clone();
        self.accent = acc.accent;
        self.region = acc.region;
        self.relay_flavor = acc.relay_flavor;
        self.site_url = acc.site_url.clone();
        self.allow_http = acc.allow_http;
        self.relay_advanced_open = acc.relay_flavor != RelayFlavor::Auto || acc.allow_http;
        self.api_key.clear();
        self.show_api_key = false;
        self.target_balance = acc.target_balance.round().clamp(1.0, 100_000.0) as i32;
        self.feedback = None;
    }

    fn open_fresh_add(&mut self) {
        self.reset_inputs_for_provider(AiProvider::DeepSeek);
    }
}

#[derive(Clone, Default)]
struct AiHookInstallerUiCache {
    statuses: Vec<crate::assist::ai_sessions::HookTargetStatus>,
    feedback: Option<(bool, String)>,
    refreshed_at: Option<std::time::Instant>,
}

fn pawkit_current_exe_for_hooks() -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("pawkit.exe"))
}

fn load_or_init_hook_installer_cache(
    ctx: &egui::Context,
    exe: &std::path::Path,
) -> AiHookInstallerUiCache {
    let key = egui::Id::new("pawkit_ai_hook_installer_cache_v1");
    let now = std::time::Instant::now();
    if let Some(mut cached) = ctx.data(|d| d.get_temp::<AiHookInstallerUiCache>(key)) {
        if cached
            .refreshed_at
            .is_some_and(|t| now.saturating_duration_since(t) < std::time::Duration::from_secs(10))
        {
            return cached;
        }
        cached.statuses = crate::assist::ai_sessions::inspect_all_hook_targets(exe);
        cached.refreshed_at = Some(now);
        ctx.data_mut(|d| d.insert_temp(key, cached.clone()));
        return cached;
    }
    let fresh = AiHookInstallerUiCache {
        statuses: crate::assist::ai_sessions::inspect_all_hook_targets(exe),
        feedback: None,
        refreshed_at: Some(now),
    };
    ctx.data_mut(|d| d.insert_temp(key, fresh.clone()));
    fresh
}

fn save_hook_installer_cache(ctx: &egui::Context, cache: AiHookInstallerUiCache) {
    let key = egui::Id::new("pawkit_ai_hook_installer_cache_v1");
    ctx.data_mut(|d| d.insert_temp(key, cache));
}

impl SettingsBookUi {
    pub(super) fn body_ai_quota(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
        jump_to: &mut Option<SettingGroup>,
    ) {
        let loc = active_locale(ui.ctx());
        let quota_active =
            crate::app::plugins::plugin_enabled_in_settings(settings, "ai-quota");
        let enabled_cnt = settings.ai_quota.enabled_accounts().len();
        let total_cnt = settings.ai_quota.accounts.len();
        let badge_txt = if !quota_active {
            l_loc(loc, "已关闭", "Off").to_string()
        } else if self.ai_quota_snap.refreshing {
            l_loc(loc, "后台同步中…", "Syncing…").to_string()
        } else if total_cnt == 0 {
            l_loc(loc, "待连接账号", "No accounts").to_string()
        } else if loc.is_english() {
            format!("{enabled_cnt}/{total_cnt} active")
        } else {
            format!("{enabled_cnt}/{total_cnt} 监控中")
        };
        let (badge_fg, badge_bg) = if quota_active && enabled_cnt > 0 {
            (pal.sage, pal.sage_soft)
        } else {
            (pal.muted, pal.subtle_bg)
        };

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;

            let mut trigger_discover = false;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if settings_primary_button(ui, l_loc(loc, "+ 添加账号", "+ Add Account"), None, pal)
                    .clicked()
                {
                    self.ai_quota_draft.open_fresh_add();
                }
                if themed_chip_button(ui, l_loc(loc, "识别本机账号", "Detect Local"), false, pal)
                    .clicked()
                {
                    trigger_discover = true;
                }
                status_pill(ui, &badge_txt, badge_fg, badge_bg);
            });
            if total_cnt == 0 {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "还未连接账号。可以添加已在用的服务，也可以识别本机工具。",
                            "No accounts connected yet. Add an AI service or auto-detect local tools.",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            }

            if trigger_discover {
                self.run_ai_local_discovery(loc, settings, flags);
            }

            if let Some((ok, msg)) = &self.ai_quota_draft.feedback {
                egui::Frame::NONE
                    .fill(if *ok { pal.sage_soft } else { pal.coral_soft })
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(msg)
                                    .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                                    .color(if *ok { pal.sage } else { pal.coral }),
                            )
                            .wrap(),
                        );
                    });
            }

            if !settings.ai_quota.accounts.is_empty() {
                card_divider(ui, pal);
                self.render_ai_connected_accounts_body(ui, pal, settings, flags);
            }

            card_divider(ui, pal);
            self.render_ai_display_and_remind_controls(ui, pal, settings, flags);

            card_divider(ui, pal);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                ui.label(
                    egui::RichText::new(l_loc(
                        loc,
                        "想让 Codex 等 AI 客户端通过 MCP 控制小兜？",
                        "Want Codex or MCP clients to control Pawkit?",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                );
                if themed_chip_button(
                    ui,
                    l_loc(loc, "AI 控制（MCP）›", "AI Control (MCP) ›"),
                    false,
                    pal,
                )
                .clicked()
                {
                    *jump_to = Some(SettingGroup::McpControl);
                }
            });
        });

        self.render_ai_composer_modal(ui, pal, settings);
    }

    fn run_ai_local_discovery(
        &mut self,
        loc: AppLocale,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let discovered = discover_local_accounts(&settings.ai_quota.accounts);
        if discovered.is_empty() {
            self.ai_quota_draft.feedback = Some((
                false,
                l_loc(
                    loc,
                    "未发现新的本机 AI 客户端（支持 Codex / Claude / Kimi Code / Kiro / OpenCode / WorkBuddy / Antigravity CLI），可在下方手动添加账号",
                    "No new local AI clients found (supports Codex / Claude / Kimi Code / Kiro / OpenCode / WorkBuddy / Antigravity CLI). You can add accounts manually.",
                )
                .into(),
            ));
        } else {
            let names: Vec<String> = discovered.iter().map(|a| a.alias.clone()).collect();
            if settings.ai_quota.selected_account_id.is_empty() {
                if let Some(first) = discovered.first() {
                    settings.ai_quota.selected_account_id = first.id.clone();
                }
            }
            settings.ai_quota.accounts.extend(discovered);
            flags.settings_changed = true;
            flags.ai_quota_changed = true;
            self.ai_quota_draft.feedback = Some((
                true,
                if loc.is_english() {
                    format!("Detected and connected: {}", names.join(", "))
                } else {
                    format!("已自动识别并连接：{}", names.join("、"))
                },
            ));
        }
    }

    fn render_ai_display_and_remind_controls(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        setting_control_row(
            ui,
            l_loc(loc, "用量显示方式", "Usage Display"),
            l_loc(loc, "切换剩余百分比或已用百分比", "Switch between remaining % and used %"),
            pal,
            |ui| {
                let opts = [
                    (AiDisplayMode::Remaining, l_loc(loc, "显示剩余 %", "Remaining %")),
                    (AiDisplayMode::Used, l_loc(loc, "显示已用 %", "Used %")),
                ];
                if segmented_control(
                    ui,
                    &mut settings.ai_quota.display_mode,
                    &opts,
                    82.0,
                    pal,
                ) {
                    flags.settings_changed = true;
                }
            },
        );

        card_divider(ui, pal);

        if setting_switch_row(
            ui,
            "ai_low_quota_remind_sw",
            l_loc(loc, "用量快用完时提醒", "Low-quota alerts"),
            l_loc(
                loc,
                "每个额度周期剩余 15% 和 3% 时各提醒一次；仅显示余额的账号在用完时提醒",
                "Alerts at 15% and 3% remaining each cycle; balance-only accounts alert when depleted",
            ),
            &mut settings.ai_quota.low_quota_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }

        if settings.ai_quota.low_quota_remind {
            let mut thresh = settings.ai_quota.low_quota_threshold_pct as i32;
            setting_control_row(
                ui,
                l_loc(loc, "胶囊红点出现时", "Capsule Warning Dot"),
                l_loc(
                    loc,
                    "只调整胶囊上的红点。弹窗固定在 15% 和 3%。",
                    "Adjusts capsule dot only; popup alerts stay at 15% and 3%.",
                ),
                pal,
                |ui| {
                    if number_stepper(
                        ui,
                        "ai_low_thresh",
                        &mut thresh,
                        5..=50,
                        5.0,
                        "%",
                        72.0,
                        pal,
                    ) {
                        settings.ai_quota.low_quota_threshold_pct = thresh as u8;
                        flags.settings_changed = true;
                    }
                },
            );
        }

        if setting_switch_row(
            ui,
            "ai_multi_ring_sw",
            l_loc(loc, "胶囊同心多环显示（最多 3 环）", "Multi-ring capsule view (up to 3)"),
            l_loc(
                loc,
                "同时在顶部胶囊里以同心圆环预览 5 小时 / 周 / 月等多个额度窗口",
                "Previews 5h, weekly, and monthly quota windows as concentric rings in the top capsule",
            ),
            &mut settings.ai_quota.capsule_multi_ring,
            pal,
        ) {
            flags.settings_changed = true;
        }
        if setting_switch_row(
            ui,
            "ai_wsl_sync_sw",
            l_loc(
                loc,
                "同步读取 WSL 发行版中的 Claude / Codex 日志（只读）",
                "Read Claude / Codex logs from WSL (read-only)",
            ),
            l_loc(
                loc,
                "在后台只读扫描非 Docker 的 WSL 用户目录 .claude / .codex 汇总本地 Token 与费用",
                "Scans non-Docker WSL .claude / .codex folders in read-only mode for local token stats",
            ),
            &mut settings.ai_quota.sync_wsl_usage,
            pal,
        ) {
            flags.settings_changed = true;
            flags.ai_quota_changed = true;
        }
        if setting_switch_row(
            ui,
            "ai_offpeak_sw",
            l_loc(loc, "谷电 / 错峰时段柔绿高亮", "Off-peak soft-green highlight"),
            l_loc(
                loc,
                "在配置的优惠时段内（如 DeepSeek 00:30–08:30），胶囊额度环自动切换为错峰柔绿标识",
                "Highlights the capsule quota ring in soft green during discount hours (e.g., DeepSeek 00:30–08:30)",
            ),
            &mut settings.ai_quota.offpeak_enabled,
            pal,
        ) {
            flags.settings_changed = true;
        }
        if settings.ai_quota.offpeak_enabled {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(l_loc(loc, "错峰时段", "Off-peak window"))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut settings.ai_quota.offpeak_start)
                            .desired_width(58.0),
                    )
                    .changed()
                {
                    flags.settings_changed = true;
                }
                ui.label(egui::RichText::new(l_loc(loc, "至", "to")).color(pal.muted));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut settings.ai_quota.offpeak_end)
                            .desired_width(58.0),
                    )
                    .changed()
                {
                    flags.settings_changed = true;
                }
            });
        }
    }

    pub(super) fn body_ai_sessions(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let active =
            crate::app::plugins::plugin_enabled_in_settings(settings, "ai-sessions");
        let (badge_txt, badge_fg, badge_bg) = if !active {
            (l_loc(loc, "已关闭", "Off").to_owned(), pal.muted, pal.subtle_bg)
        } else if self.ai_sessions_snap.blocked_count > 0 {
            (
                if loc.is_english() {
                    format!("Needs action {}", self.ai_sessions_snap.blocked_count)
                } else {
                    format!("待操作 {}", self.ai_sessions_snap.blocked_count)
                },
                pal.coral,
                pal.coral_soft,
            )
        } else if self.ai_sessions_snap.active_count > 0 {
            (
                if loc.is_english() {
                    format!("Active {}", self.ai_sessions_snap.active_count)
                } else {
                    format!("进行中 {}", self.ai_sessions_snap.active_count)
                },
                pal.sage,
                pal.sage_soft,
            )
        } else {
            (l_loc(loc, "监听中", "Watching").to_owned(), pal.sage, pal.sage_soft)
        };

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                status_pill(ui, &badge_txt, badge_fg, badge_bg);
                ui.label(
                    egui::RichText::new(l_loc(
                        loc,
                        "工具完成任务或等你操作时，小兜会在桌面提醒。",
                        "Alerts you on the desktop when an AI tool finishes or needs input.",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                );
                if themed_chip_button(ui, l_loc(loc, "显示示例", "Test Alert"), false, pal).clicked()
                {
                    flags.extra_commands.push(StageCommand::SendTestAiReminder);
                }
            });

            card_divider(ui, pal);
            if setting_switch_row(
                ui,
                "ai_sessions_preview_text",
                l_loc(loc, "在收起时显示结果和问题原文", "Preview results & questions when collapsed"),
                l_loc(
                    loc,
                    "结果和问题会显示在桌面顶部。你可以只为选定的工具显示原文。",
                    "Shows snippets at the top of your screen. Can be toggled per tool below.",
                ),
                &mut settings.ai_sessions.preview_text,
                pal,
            ) {
                flags.ai_sessions_changed = true;
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "ai_sessions_extract_conclusion_sw",
                l_loc(loc, "提取末尾「小兜：」结论行", "Extract trailing 'Pawkit:' summary line"),
                l_loc(
                    loc,
                    "关闭原文预览时也能展示回复末行的小兜结论（零额外模型调用；锁屏/全屏仍自动隐藏）",
                    "Shows a final 'Pawkit:' / '小兜：' summary line even with preview off (zero extra model calls; hidden when locked)",
                ),
                &mut settings.ai_sessions.extract_conclusion_line,
                pal,
            ) {
                flags.ai_sessions_changed = true;
                flags.settings_changed = true;
            }
            if settings.ai_sessions.extract_conclusion_line {
                let snippet = l_loc(
                    loc,
                    "仅当我要求通过小兜汇报，或任务结束需要给我一句话总结时，在最终回复最后一行单独写：小兜：<不超过 40 字的一句结论>",
                    "Only when asked to report via Pawkit or when a one-line final summary is needed, end your final reply with a single line: Pawkit: <one concise sentence>",
                );
                egui::Frame::NONE
                    .fill(pal.subtle_bg)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                            ui.label(
                                egui::RichText::new(l_loc(
                                    loc,
                                    "AGENTS.md 结论行约定",
                                    "AGENTS.md Summary Snippet",
                                ))
                                .font(sfont_w(TypeRole::Caption, Weight::Medium))
                                .color(pal.text),
                            );
                            if themed_chip_button(
                                ui,
                                l_loc(loc, "复制提示词", "Copy Snippet"),
                                false,
                                pal,
                            )
                            .clicked()
                            {
                                ui.ctx().copy_text(snippet.to_owned());
                                flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                                    loc,
                                    "已复制小兜结论行提示词片段",
                                    "Copied Pawkit summary prompt snippet",
                                )));
                            }
                        });
                        ui.add_space(3.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(snippet)
                                    .font(sfont(TypeRole::Footnote))
                                    .color(pal.muted),
                            )
                            .wrap(),
                        );
                    });
                ui.add_space(2.0);
            }
            if setting_switch_row(
                ui,
                "ai_sessions_notify_complete_sw",
                l_loc(loc, "任务完成时弹出提醒横幅", "Banner when task completes"),
                l_loc(
                    loc,
                    "本轮任务完成时在顶部胶囊与桌宠弹出提醒",
                    "Shows a reminder banner on the capsule and pet when a turn finishes",
                ),
                &mut settings.ai_sessions.notify_on_complete,
                pal,
            ) {
                flags.ai_sessions_changed = true;
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "ai_sessions_notify_blocked_sw",
                l_loc(loc, "等待审批或提问时高优提醒", "Priority alert for approvals & questions"),
                l_loc(
                    loc,
                    "遇到命令审批、权限确认或向你提问时立即提示",
                    "Alerts immediately on command approvals, permissions, or questions",
                ),
                &mut settings.ai_sessions.notify_on_blocked,
                pal,
            ) {
                flags.ai_sessions_changed = true;
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "ai_sessions_suppress_fg_sw",
                l_loc(loc, "目标客户端在前台时自动静默", "Mute when target app is focused"),
                l_loc(
                    loc,
                    "勾选后，当你正在对应 AI 工具窗口前查看回复时不再弹窗（测试提醒时建议关闭）",
                    "Suppresses popups while viewing the active AI app (disable when testing alerts)",
                ),
                &mut settings.ai_sessions.suppress_when_foreground,
                pal,
            ) {
                flags.ai_sessions_changed = true;
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "ai_sessions_capsule_sw",
                l_loc(loc, "顶部胶囊与刘海显示状态指示", "Show status dot on top capsule"),
                "",
                &mut settings.ai_sessions.show_capsule_indicator,
                pal,
            ) {
                flags.ai_sessions_changed = true;
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "ai_sessions_non_desktop_sw",
                l_loc(loc, "同时显示 CLI / IDE 会话", "Include CLI & IDE sessions"),
                l_loc(
                    loc,
                    "包含命令行 CLI、VS Code / Cursor / Windsurf / Trae 等 IDE 扩展及桌面端会话",
                    "Includes CLI tools, VS Code / Cursor / Windsurf / Trae extensions, and desktop apps",
                ),
                &mut settings.ai_sessions.show_non_desktop_sessions,
                pal,
            ) {
                flags.ai_sessions_changed = true;
                flags.settings_changed = true;
            }

            self.render_ai_notice_sources(ui, pal, settings, flags);
            self.render_ai_hook_installer_card(ui, pal);
        });
    }

    fn render_ai_notice_sources(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        use crate::assist::ai_sessions::{AgentProvider as Provider, PhaseSource};
        let loc = active_locale(ui.ctx());
        let hooks = load_or_init_hook_installer_cache(ui.ctx(), &pawkit_current_exe_for_hooks());
        let snapshot = &self.ai_sessions_snap;
        let cfg = &mut settings.ai_sessions;
        ui.add_space(6.0);
        egui::Frame::NONE
            .fill(pal.subtle_bg)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                egui::CollapsingHeader::new(
                    egui::RichText::new(l_loc(loc, "选择提醒的 AI 工具", "Choose AI Tools to Monitor"))
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.text),
                )
                .id_salt("ai_notice_sources_collapsing")
                .show(ui, |ui| {
                    if snapshot.windows_notifications_allowed == Some(false) {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(l_loc(
                                    loc,
                                    "Windows 通知读取不可用。只依赖系统通知的工具暂时收不到提醒。",
                                    "Windows notification listener unavailable. Tools relying only on system toasts won't trigger alerts.",
                                ))
                                .font(sfont(TypeRole::Footnote))
                                .color(pal.muted),
                            )
                            .wrap(),
                        );
                    }
                    if !cfg.notice_preferences.is_empty()
                        && themed_chip_button(
                            ui,
                            l_loc(loc, "恢复全部工具", "Reset All Tools"),
                            false,
                            pal,
                        )
                        .clicked()
                    {
                        cfg.notice_preferences.clear();
                        flags.ai_sessions_changed = true;
                        flags.settings_changed = true;
                    }
                    for &provider in Provider::ALL {
                        let hook = hooks
                            .statuses
                            .iter()
                            .find(|entry| entry.target.provider() == provider);
                        let hook_seen = snapshot.hook_event_providers.contains(&provider);
                        let native = snapshot.sessions.iter().any(|session| {
                            session.key.provider == provider
                                && !session.key.thread_id.starts_with("wpn-")
                                && session.phase_source == PhaseSource::Rollout
                        });
                        let windows = snapshot.windows_notifications_allowed == Some(true)
                            && (provider == Provider::Trae
                                || snapshot.system_notice_providers.contains(&provider));
                        let (channel, ch_fg, ch_bg) = if hook_seen {
                            (
                                l_loc(loc, "已接入 · 已收到连接事件", "Connected · Events received"),
                                pal.sage,
                                pal.sage_soft,
                            )
                        } else if native {
                            (
                                l_loc(loc, "已接入 · 可读本机会话", "Connected · Local sessions"),
                                pal.sage,
                                pal.sage_soft,
                            )
                        } else if hook.is_some_and(|h| h.installed && h.health_note.is_none()) {
                            (
                                l_loc(loc, "已配置连接 · 等待事件", "Hook configured · Waiting"),
                                pal.sapphire,
                                pal.sapphire_soft,
                            )
                        } else if windows {
                            (
                                l_loc(loc, "仅系统通知", "System toast only"),
                                pal.caramel,
                                pal.caramel_soft,
                            )
                        } else {
                            (l_loc(loc, "需接入", "Setup needed"), pal.muted, pal.card_bg)
                        };
                        let (result, question, destination) = if loc.is_english() {
                            match provider {
                                Provider::Codex => ("Result text", "Question text", "Jump to session"),
                                Provider::ClaudeCode => ("Result text", "Question text", "Open app"),
                                Provider::GeminiCli => ("Hook for result", "Wait status", "Session list"),
                                Provider::Cline => ("Ext result text", "Ext question text", "Open editor"),
                                Provider::Kiro | Provider::WorkBuddy | Provider::Windsurf => {
                                    ("Task done", "Question text if ID", "Open app")
                                }
                                Provider::Antigravity
                                | Provider::OpenCode
                                | Provider::CursorAgent => ("Task done", "Wait status", "Open app"),
                                Provider::Trae => ("System toast", "Wait status", "Open app"),
                                Provider::QwenCode | Provider::KimiCli | Provider::Custom => {
                                    ("Task done", "Wait status", "Session list")
                                }
                            }
                        } else {
                            match provider {
                                Provider::Codex => ("结果原文", "问题原文", "桌面会话定位"),
                                Provider::ClaudeCode => ("结果原文", "问题原文", "打开应用"),
                                Provider::GeminiCli => ("结果原文需连接", "等待状态", "会话列表"),
                                Provider::Cline => ("扩展结果原文", "扩展问题原文", "打开编辑器"),
                                Provider::Kiro | Provider::WorkBuddy | Provider::Windsurf => {
                                    ("任务结束", "有问题编号时显示题文", "打开应用")
                                }
                                Provider::Antigravity
                                | Provider::OpenCode
                                | Provider::CursorAgent => ("任务结束", "等待状态", "打开应用"),
                                Provider::Trae => ("系统通知", "等待状态", "打开应用"),
                                Provider::QwenCode | Provider::KimiCli | Provider::Custom => {
                                    ("任务结束", "等待状态", "会话列表")
                                }
                            }
                        };
                        ui.push_id(("ai_notice_source", provider.id_str()), |ui| {
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                                let label = match provider {
                                    Provider::Codex => {
                                        l_loc(loc, "Codex 桌面版 / CLI", "Codex Desktop / CLI")
                                    }
                                    Provider::Cline => "Cline / Roo Code",
                                    Provider::WorkBuddy => "WorkBuddy / CodeBuddy",
                                    _ => provider.label(),
                                };
                                ui.label(
                                    egui::RichText::new(label)
                                        .font(sfont_w(TypeRole::Body, Weight::Medium))
                                        .color(pal.text),
                                );
                                status_pill(ui, channel, ch_fg, ch_bg);
                                if themed_chip_button(
                                    ui,
                                    l_loc(loc, "只提醒此工具", "Only This"),
                                    false,
                                    pal,
                                )
                                .clicked()
                                {
                                    for other in Provider::ALL {
                                        let mut preference = cfg.notice_preference(*other);
                                        preference.complete = provider == *other;
                                        preference.attention = provider == *other;
                                        cfg.notice_preferences
                                            .insert(other.id_str().to_owned(), preference);
                                    }
                                    flags.ai_sessions_changed = true;
                                    flags.settings_changed = true;
                                }
                            });
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!(
                                        "{result} · {question} · {destination}"
                                    ))
                                    .font(sfont(TypeRole::Footnote))
                                    .color(pal.muted),
                                )
                                .wrap(),
                            );
                            let mut preference = cfg.notice_preference(provider);
                            let changed = ui
                                .horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                                    let mut dirty = false;
                                    if themed_chip_button(
                                        ui,
                                        l_loc(loc, "任务结束", "Completed"),
                                        preference.complete,
                                        pal,
                                    )
                                    .clicked()
                                    {
                                        preference.complete = !preference.complete;
                                        dirty = true;
                                    }
                                    if themed_chip_button(
                                        ui,
                                        l_loc(loc, "等待操作", "Needs Input"),
                                        preference.attention,
                                        pal,
                                    )
                                    .clicked()
                                    {
                                        preference.attention = !preference.attention;
                                        dirty = true;
                                    }
                                    ui.add_enabled_ui(cfg.preview_text, |ui| {
                                        if themed_chip_button(
                                            ui,
                                            l_loc(loc, "显示原文", "Preview Text"),
                                            cfg.preview_text && preference.preview,
                                            pal,
                                        )
                                        .clicked()
                                        {
                                            preference.preview = !preference.preview;
                                            dirty = true;
                                        }
                                    });
                                    dirty
                                })
                                .inner;
                            if changed {
                                cfg.notice_preferences
                                    .insert(provider.id_str().to_owned(), preference);
                                flags.ai_sessions_changed = true;
                                flags.settings_changed = true;
                            }
                        });
                    }
                });
            });
    }

    fn render_ai_hook_installer_card(&self, ui: &mut egui::Ui, pal: &SettingsPalette) {
        use crate::assist::ai_sessions::{
            inspect_all_hook_targets, install_hook_target, uninstall_hook_target, HookTarget,
        };

        let loc = active_locale(ui.ctx());
        let exe = pawkit_current_exe_for_hooks();
        let mut cache = load_or_init_hook_installer_cache(ui.ctx(), &exe);
        let mut cache_dirty = false;

        ui.add_space(6.0);
        egui::Frame::NONE
            .fill(pal.subtle_bg)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                    ui.label(
                        egui::RichText::new(l_loc(loc, "连接工具", "Hook Integrations"))
                            .font(sfont_w(TypeRole::Callout, Weight::Medium))
                            .color(pal.text),
                    );
                    let installed_cnt = cache.statuses.iter().filter(|s| s.installed).count();
                    let (pill_txt, pill_fg, pill_bg) = if installed_cnt > 0 {
                        (
                            if loc.is_english() {
                                format!("{installed_cnt} connected")
                            } else {
                                format!("已接入 {installed_cnt} 项")
                            },
                            pal.sage,
                            pal.sage_soft,
                        )
                    } else {
                        (l_loc(loc, "未安装", "Not installed").to_owned(), pal.muted, pal.card_bg)
                    };
                    status_pill(ui, &pill_txt, pill_fg, pill_bg);
                    if themed_chip_button(ui, l_loc(loc, "刷新", "Refresh"), false, pal).clicked() {
                        cache.statuses = inspect_all_hook_targets(&exe);
                        cache.feedback = None;
                        cache.refreshed_at = Some(std::time::Instant::now());
                        cache_dirty = true;
                    }
                });

                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "有些工具可以直接读取本机会话。有些需要连接后才会向小兜发送结果或问题。连接时会备份原有配置。",
                            "Some tools are read directly from local logs; others need a hook to send results and questions. Existing configs are backed up first.",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                    )
                    .wrap(),
                );

                if let Some((ok, msg)) = &cache.feedback {
                    egui::Frame::NONE
                        .fill(if *ok { pal.sage_soft } else { pal.coral_soft })
                        .corner_radius(7.0)
                        .inner_margin(egui::Margin::symmetric(9, 5))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(msg)
                                        .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                                        .color(if *ok { pal.sage } else { pal.coral }),
                                )
                                .wrap(),
                            );
                        });
                }

                // Highlight detected / installed tools first while preserving canonical order
                let mut indices: Vec<usize> = (0..cache.statuses.len()).collect();
                indices.sort_by_key(|&i| {
                    let st = &cache.statuses[i];
                    let rank = if st.installed {
                        0u8
                    } else if st.tool_detected {
                        1u8
                    } else {
                        2u8
                    };
                    (rank, i)
                });

                let mut pending_action: Option<(HookTarget, bool)> = None;
                for idx in indices {
                    let st = &cache.statuses[idx];
                    let dot_col = if st.installed && st.health_note.is_none() {
                        pal.sage
                    } else if st.installed {
                        pal.caramel
                    } else if st.tool_detected {
                        pal.sapphire
                    } else {
                        pal.muted
                    };
                    let state_text = if let Some(note) = &st.health_note {
                        note.as_str()
                    } else if st.installed {
                        l_loc(loc, "已接入", "Connected")
                    } else if st.tool_detected {
                        l_loc(loc, "检测到本机", "Detected")
                    } else {
                        l_loc(loc, "未检测到", "Not found")
                    };
                    let state_col = if st.health_note.is_some() {
                        pal.coral
                    } else if st.installed {
                        pal.sage
                    } else {
                        pal.muted
                    };

                    ui.push_id(("ai_hook_row", st.target.id_str()), |ui| {
                        let row_w = ui.available_width().max(120.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(row_w, 26.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if st.installed {
                                    if themed_chip_button(ui, l_loc(loc, "移除", "Remove"), false, pal).clicked() {
                                        pending_action = Some((st.target, false));
                                    }
                                    if st.health_note.is_some()
                                        && themed_chip_button(ui, l_loc(loc, "重装", "Reinstall"), true, pal).clicked()
                                    {
                                        pending_action = Some((st.target, true));
                                    }
                                } else if themed_chip_button(
                                    ui,
                                    l_loc(loc, "接入", "Connect"),
                                    st.tool_detected,
                                    pal,
                                )
                                .clicked()
                                {
                                    pending_action = Some((st.target, true));
                                }

                                let left_w = (ui.available_width() - 6.0).max(40.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, 24.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_max_width(left_w);
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            Vec2::splat(10.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            dot_rect.center(),
                                            3.2_f32,
                                            dot_col,
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(st.target.label())
                                                    .font(sfont_w(
                                                        TypeRole::Footnote,
                                                        Weight::Medium,
                                                    ))
                                                    .color(pal.text),
                                            )
                                            .selectable(false)
                                            .extend(),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(state_text)
                                                    .font(sfont(TypeRole::Caption))
                                                    .color(state_col),
                                            )
                                            .selectable(false)
                                            .truncate(),
                                        );
                                    },
                                );
                            },
                        );
                    });
                }

                if let Some((target, do_install)) = pending_action {
                    let result = if do_install {
                        install_hook_target(target, &exe).map(|path| {
                            if loc.is_english() {
                                format!(
                                    "Connected {} hook (existing config backed up, custom hooks preserved: {})",
                                    target.label(),
                                    path.display()
                                )
                            } else {
                                format!(
                                    "已接入 {} Hook（已自动备份原配置并保留自定义 Hook：{}）",
                                    target.label(),
                                    path.display()
                                )
                            }
                        })
                    } else {
                        uninstall_hook_target(target).map(|removed| {
                            if removed {
                                if loc.is_english() {
                                    format!(
                                        "Removed {} hook (existing config backed up, your custom hooks preserved)",
                                        target.label()
                                    )
                                } else {
                                    format!(
                                        "已移除 {} Hook（已自动备份原配置，保留你的自定义 Hook）",
                                        target.label()
                                    )
                                }
                            } else if loc.is_english() {
                                format!("No Pawkit-managed hook found for {}", target.label())
                            } else {
                                format!("{} 当前无 Pawkit 托管 Hook", target.label())
                            }
                        })
                    };
                    cache.feedback = Some(match result {
                        Ok(msg) => (true, msg),
                        Err(err) => (
                            false,
                            if loc.is_english() {
                                format!("Failed to update {} hook: {err}", target.label())
                            } else {
                                format!("操作 {} Hook 失败：{err}", target.label())
                            },
                        ),
                    });
                    cache.statuses = inspect_all_hook_targets(&exe);
                    cache.refreshed_at = Some(std::time::Instant::now());
                    cache_dirty = true;
                }
            });

        if cache_dirty {
            save_hook_installer_cache(ui.ctx(), cache);
        }
    }

    fn render_ai_composer_modal(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
    ) {
        if self.ai_quota_draft.composer_open {
            if ui.input(|input| input.viewport().close_requested()) {
                self.ai_quota_draft.close_composer();
                return;
            }
            let loc = active_locale(ui.ctx());
            let ctx = ui.ctx().clone();
            let dialog = egui::Modal::new(egui::Id::new("ai_connection_modal")).show(&ctx, |ui| {
                ui.set_style(super::settings_scoped_style(ui.style(), pal));
                ui.set_width((ctx.screen_rect().width() - 48.0).clamp(240.0, 570.0));
                egui::ScrollArea::vertical()
                    .max_height((ctx.screen_rect().height() - 115.0).max(190.0))
                    .show(ui, |ui| {
                        self.render_ai_account_composer_card(ui, pal, settings);
                    });
                themed_chip_button(ui, l_loc(loc, "取消并返回", "Cancel & Back"), false, pal).clicked()
            });
            if dialog.should_close() || dialog.inner {
                self.ai_quota_draft.close_composer();
            }
        }
    }

    #[allow(dead_code)]
    pub(super) fn card_ai_quota(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let quota_active =
            crate::app::plugins::plugin_enabled_in_settings(settings, "ai-quota");
        let enabled_cnt = settings.ai_quota.enabled_accounts().len();
        let total_cnt = settings.ai_quota.accounts.len();
        let badge_txt = if !quota_active {
            l_loc(loc, "已关闭", "Off").to_string()
        } else if self.ai_quota_snap.refreshing {
            l_loc(loc, "后台同步中…", "Syncing…").to_string()
        } else if total_cnt == 0 {
            l_loc(loc, "待连接账号", "No accounts").to_string()
        } else if loc.is_english() {
            format!("{enabled_cnt}/{total_cnt} active")
        } else {
            format!("{enabled_cnt}/{total_cnt} 监控中")
        };
        let (badge_fg, badge_bg) = if quota_active && enabled_cnt > 0 {
            (pal.sage, pal.sage_soft)
        } else {
            (pal.muted, pal.subtle_bg)
        };

        settings_card(
            ui,
            pal,
            l_loc(loc, "AI 账号与用量", "AI Accounts & Quota"),
            Some((&badge_txt, badge_fg, badge_bg)),
            |ui| {
                let mut trigger_discover = false;
                ui.horizontal_wrapped(|ui| {
                    if settings_primary_button(
                        ui,
                        l_loc(loc, "+ 添加账号", "+ Add Account"),
                        None,
                        pal,
                    )
                    .clicked()
                    {
                        self.ai_quota_draft.open_fresh_add();
                    }
                    if themed_chip_button(
                        ui,
                        l_loc(loc, "识别本机账号", "Detect Local"),
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        trigger_discover = true;
                    }
                });
                if total_cnt == 0 {
                    ui.label(l_loc(
                        loc,
                        "还未连接账号。可以添加已在用的服务，也可以识别本机工具。",
                        "No accounts connected yet. Add a service or detect local AI tools.",
                    ));
                }

                if trigger_discover {
                    self.run_ai_local_discovery(loc, settings, flags);
                }

                if let Some((ok, msg)) = &self.ai_quota_draft.feedback {
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(if *ok { pal.sage_soft } else { pal.coral_soft })
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(msg)
                                    .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                                    .color(if *ok { pal.sage } else { pal.coral }),
                            );
                        });
                }

                card_divider(ui, pal);

                let mut quota_enabled = quota_active;
                if setting_switch_row(
                    ui,
                    "ai_quota_enable_sw",
                    l_loc(loc, "自动更新用量", "Auto-Refresh Quota"),
                    l_loc(
                        loc,
                        "每 3 分钟更新一次。密钥安全保存在此电脑上",
                        "Refreshes every 3 minutes. Credentials are stored safely on this PC.",
                    ),
                    &mut quota_enabled,
                    pal,
                ) {
                    crate::app::plugins::set_plugin_enabled_in_settings(
                        settings,
                        "ai-quota",
                        quota_enabled,
                    );
                    flags.settings_changed = true;
                    flags.plugins_changed = true;
                    flags.ai_quota_changed = true;
                }
            },
        );

        if !settings.ai_quota.accounts.is_empty() {
            ui.add_space(12.0);
            self.render_ai_connected_accounts_card(ui, pal, settings, flags);
        }

        ui.add_space(12.0);
        settings_card(
            ui,
            pal,
            l_loc(loc, "显示与提醒偏好", "Display & Alerts"),
            None,
            |ui| {
                self.render_ai_display_and_remind_controls(ui, pal, settings, flags);
            },
        );
        self.render_ai_composer_modal(ui, pal, settings);
    }

    pub(crate) fn poll_ai_quota_verification(
        &mut self,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = settings.locale;
        let outcome = self
            .ai_quota_draft
            .verify_rx
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(res) => Some(Some(res)),
                Err(TryRecvError::Disconnected) => Some(None),
                Err(TryRecvError::Empty) => None,
            });
        let Some(done) = outcome else {
            return;
        };
        self.ai_quota_draft.verify_rx = None;
        self.ai_quota_draft.verify_cancel = None;
        let pending = self.ai_quota_draft.pending_account.take();

        match (done, pending) {
            (Some(Ok((snap, _elapsed_ms))), Some((acc, raw_secret, is_edit))) => {
                if let Some(secret) = raw_secret {
                    if let Err(err) =
                        save_ai_secret_for_provider(acc.provider, &acc.secret_slot, &secret)
                    {
                        self.ai_quota_draft.feedback = Some((false, err));
                        return;
                    }
                }
                let summary = summarize_snapshot_inline(loc, &snap);
                let name = acc.display_name().to_string();
                commit_account_to_settings(settings, acc.clone(), is_edit);
                flags
                    .extra_commands
                    .push(StageCommand::SeedAiQuotaVerified(acc, snap));
                self.ai_quota_draft.api_key.clear();
                self.ai_quota_draft.alias.clear();
                self.ai_quota_draft.editing_account_id = None;
                self.ai_quota_draft.composer_open = false;
                self.ai_quota_draft.feedback = Some((
                    true,
                    if loc.is_english() {
                        format!(
                            "{} \"{name}\" · {summary}",
                            if is_edit { "Updated" } else { "Connected" }
                        )
                    } else {
                        format!(
                            "已{}「{name}」 · {summary}",
                            if is_edit { "更新" } else { "连接" }
                        )
                    },
                ));
                flags.settings_changed = true;
                flags.ai_quota_changed = true;
                flags.save_now = true;
            }
            (Some(Err(err)), _) => {
                self.ai_quota_draft.feedback = Some((
                    false,
                    if loc.is_english() {
                        format!("Verification failed: {err}")
                    } else {
                        format!("验证未通过：{err}")
                    },
                ));
            }
            (None, Some(_)) => {
                self.ai_quota_draft.feedback = Some((
                    false,
                    l_loc(loc, "验证中断，请重试。", "Verification interrupted. Please retry.")
                        .into(),
                ));
            }
            _ => {}
        }
    }

    fn render_ai_account_composer_card(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
    ) {
        let loc = active_locale(ui.ctx());
        let verifying = self.ai_quota_draft.verify_rx.is_some();
        let is_editing = self.ai_quota_draft.editing_account_id.is_some();
        let card_title = if is_editing {
            l_loc(loc, "编辑 AI 账号配置", "Edit AI Account")
        } else {
            l_loc(loc, "添加 AI 账号或中转站", "Add AI Account or Relay")
        };

        settings_card(ui, pal, card_title, None, |ui| {
            let provider_opts: Vec<(AiProvider, &str)> = AiProvider::ALL
                .iter()
                .map(|&p| (p, ai_provider_picker_label(loc, p)))
                .collect();
            let mut chosen_provider = self.ai_quota_draft.provider;
            setting_control_row(ui, l_loc(loc, "服务渠道", "Provider"), "", pal, |ui| {
                ui.add_enabled_ui(!verifying && !is_editing, |ui| {
                    if settings_dropdown(
                        ui,
                        "ai_provider_picker",
                        &mut chosen_provider,
                        &provider_opts,
                        256.0,
                        pal,
                    ) && chosen_provider != self.ai_quota_draft.provider
                    {
                        self.ai_quota_draft
                            .reset_inputs_for_provider(chosen_provider);
                    }
                });
            });

            ui.add(
                egui::Label::new(
                    egui::RichText::new(ai_provider_setup_hint(loc, self.ai_quota_draft.provider))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                )
                .wrap(),
            );

            card_divider(ui, pal);

            let p = self.ai_quota_draft.provider;
            setting_control_row(
                ui,
                l_loc(loc, "显示备注名", "Display Name"),
                l_loc(loc, "留空默认使用渠道名", "Leave blank to use provider name"),
                pal,
                |ui| {
                    ui.add_enabled_ui(!verifying, |ui| {
                        ui.add_sized(
                            [200.0, 28.0],
                            egui::TextEdit::singleline(&mut self.ai_quota_draft.alias)
                                .margin(egui::Margin::symmetric(8, 5))
                                .hint_text(ai_provider_label(loc, p)),
                        );
                    });
                },
            );

            setting_control_row(
                ui,
                l_loc(loc, "进度颜色", "Accent Color"),
                l_loc(
                    loc,
                    "默认使用工具的颜色，也可以自己选",
                    "Uses provider brand color by default, or pick a custom one",
                ),
                pal,
                |ui| {
                    ui.add_enabled_ui(!verifying, |ui| {
                        let _ = render_ai_accent_dots(
                            ui,
                            p,
                            &mut self.ai_quota_draft.accent,
                            pal,
                        );
                    });
                },
            );

            if p.supports_region() {
                setting_control_row(ui, l_loc(loc, "站点区域", "Region"), "", pal, |ui| {
                    ui.add_enabled_ui(!verifying, |ui| {
                        let reg_opts = [
                            (AiRegion::Cn, l_loc(loc, "国内站", "China")),
                            (AiRegion::Global, l_loc(loc, "国际站", "Global")),
                        ];
                        segmented_control(
                            ui,
                            &mut self.ai_quota_draft.region,
                            &reg_opts,
                            68.0,
                            pal,
                        );
                    });
                });
            }

            if p.is_relay() {
                setting_control_row(
                    ui,
                    l_loc(loc, "中转站地址", "Relay Base URL"),
                    l_loc(loc, "填服务的主网址即可", "Enter the service's main base URL"),
                    pal,
                    |ui| {
                        ui.add_enabled_ui(!verifying, |ui| {
                            ui.add_sized(
                                [256.0, 28.0],
                                egui::TextEdit::singleline(&mut self.ai_quota_draft.site_url)
                                    .margin(egui::Margin::symmetric(8, 5))
                                    .hint_text("https://api.example.com"),
                            );
                        });
                    },
                );
                let adv_summary = if self.ai_quota_draft.relay_flavor == RelayFlavor::Auto
                    && !self.ai_quota_draft.allow_http
                {
                    l_loc(loc, "自动识别接口 · HTTPS", "Auto-detect · HTTPS")
                } else {
                    l_loc(loc, "已自定义", "Customized")
                };
                collapsible_drawer_header(
                    ui,
                    l_loc(loc, "高级接口选项", "Advanced Options"),
                    adv_summary,
                    &mut self.ai_quota_draft.relay_advanced_open,
                    pal,
                );
                if self.ai_quota_draft.relay_advanced_open {
                    setting_control_row(
                        ui,
                        l_loc(loc, "中转站接口类型", "Relay API Type"),
                        "",
                        pal,
                        |ui| {
                            ui.add_enabled_ui(!verifying, |ui| {
                                let flv_opts = [
                                    (RelayFlavor::Auto, l_loc(loc, "自动识别", "Auto")),
                                    (RelayFlavor::NewApi, "New API"),
                                    (RelayFlavor::Sub2Api, "Sub2API"),
                                    (RelayFlavor::OneApi, "One API"),
                                ];
                                segmented_control(
                                    ui,
                                    &mut self.ai_quota_draft.relay_flavor,
                                    &flv_opts,
                                    66.0,
                                    pal,
                                );
                            });
                        },
                    );
                    ui.add_enabled_ui(!verifying, |ui| {
                        setting_switch_row(
                            ui,
                            "ai_relay_allow_http",
                            l_loc(loc, "允许连接局域网的 HTTP 服务", "Allow LAN HTTP Connections"),
                            l_loc(
                                loc,
                                "只在连接自己的局域网服务时开启，公网请使用 HTTPS",
                                "Enable only for local/LAN relays; use HTTPS over public networks",
                            ),
                            &mut self.ai_quota_draft.allow_http,
                            pal,
                        );
                    });
                }
            }

            if p == AiProvider::GeminiWeb {
                setting_control_row(
                    ui,
                    l_loc(loc, "Google 邮箱（可选）", "Google Email (Optional)"),
                    l_loc(
                        loc,
                        "多账号登录时用于指定 authuser，留空默认主账号",
                        "Selects authuser when signed into multiple accounts; blank uses primary",
                    ),
                    pal,
                    |ui| {
                        ui.add_enabled_ui(!verifying, |ui| {
                            ui.add_sized(
                                [256.0, 28.0],
                                egui::TextEdit::singleline(&mut self.ai_quota_draft.site_url)
                                    .margin(egui::Margin::symmetric(8, 5))
                                    .hint_text("name@gmail.com"),
                            );
                        });
                    },
                );
            }

            if p.accepts_secret() {
                let key_sub = if is_editing {
                    l_loc(
                        loc,
                        "留空继续使用原凭据，填入新内容即可替换",
                        "Leave blank to keep current credential, or enter a new one",
                    )
                } else if p.secret_optional() {
                    l_loc(
                        loc,
                        "留空自动识别本机客户端，手动填写则安全保存于此电脑",
                        "Leave blank to detect local client; manual input is stored safely locally",
                    )
                } else {
                    l_loc(
                        loc,
                        "凭据安全保存于这台电脑",
                        "Credentials are stored securely on this PC",
                    )
                };
                setting_control_row(ui, ai_provider_secret_label(loc, p), key_sub, pal, |ui| {
                    let toggle_lbl = if self.ai_quota_draft.show_api_key {
                        l_loc(loc, "隐藏", "Hide")
                    } else {
                        l_loc(loc, "显示", "Show")
                    };
                    if themed_chip_button(ui, toggle_lbl, self.ai_quota_draft.show_api_key, pal)
                        .clicked()
                    {
                        self.ai_quota_draft.show_api_key = !self.ai_quota_draft.show_api_key;
                    }
                    ui.add_enabled_ui(!verifying, |ui| {
                        ui.add_sized(
                            [210.0, 28.0],
                            egui::TextEdit::singleline(&mut self.ai_quota_draft.api_key)
                                .margin(egui::Margin::symmetric(8, 5))
                                .password(!self.ai_quota_draft.show_api_key)
                                .hint_text(if is_editing {
                                    l_loc(loc, "留空保持原凭据", "Leave blank to keep")
                                } else {
                                    ai_provider_secret_hint(loc, p)
                                }),
                        );
                    });
                });
            }

            if p.uses_target_balance() {
                setting_control_row(
                    ui,
                    l_loc(loc, "进度满格对应的金额", "Full-Bar Balance"),
                    l_loc(
                        loc,
                        "用这个金额和当前余额比较，显示剩余比例",
                        "Reference balance used to compute the remaining bar percentage",
                    ),
                    pal,
                    |ui| {
                        ui.add_enabled_ui(!verifying, |ui| {
                            number_stepper(
                                ui,
                                "ai_target_bal_step",
                                &mut self.ai_quota_draft.target_balance,
                                1..=100_000,
                                10.0,
                                "",
                                88.0,
                                pal,
                            );
                        });
                    },
                );
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let btn_txt = if verifying {
                    l_loc(loc, "正在检查连接…", "Verifying…")
                } else if is_editing {
                    l_loc(loc, "验证并更新", "Verify & Update")
                } else {
                    l_loc(loc, "验证并连接", "Verify & Connect")
                };
                if !verifying
                    && settings_primary_button(ui, btn_txt, None, pal).clicked()
                {
                    match self.build_draft_account(loc, settings) {
                        Ok((acc, secret_opt, is_edit)) => {
                            let cancel = Arc::new(AtomicBool::new(false));
                            let ctx_clone = ui.ctx().clone();
                            let rx = spawn_verify_account(
                                acc.clone(),
                                secret_opt.clone(),
                                Arc::clone(&cancel),
                                move || ctx_clone.request_repaint_of(ViewportId::ROOT),
                            );
                            self.ai_quota_draft.verify_cancel = Some(cancel);
                            self.ai_quota_draft.pending_account =
                                Some((acc, secret_opt, is_edit));
                            self.ai_quota_draft.verify_rx = Some(rx);
                            self.ai_quota_draft.feedback = None;
                        }
                        Err(e) => {
                            self.ai_quota_draft.feedback = Some((false, e));
                        }
                    }
                } else if verifying {
                    status_pill(
                        ui,
                        l_loc(loc, "正在检查连接…", "Verifying…"),
                        pal.caramel,
                        pal.caramel_soft,
                    );
                    if themed_chip_button(ui, l_loc(loc, "取消验证", "Cancel"), false, pal).clicked() {
                        self.ai_quota_draft.cancel_in_flight_verify();
                        self.ai_quota_draft.feedback = Some((
                            false,
                            l_loc(loc, "已取消验证", "Verification canceled").into(),
                        ));
                    }
                }


            });
        });
    }

    fn build_draft_account(
        &self,
        loc: AppLocale,
        settings: &Settings,
    ) -> Result<(AiAccount, Option<String>, bool), String> {
        let d = &self.ai_quota_draft;
        let p = d.provider;
        let editing_existing = d
            .editing_account_id
            .as_deref()
            .and_then(|id| settings.ai_quota.accounts.iter().find(|a| a.id == id));

        // 防止重复添加同一个本机免配置客户端
        if editing_existing.is_none()
            && p.is_local()
            && settings.ai_quota.accounts.iter().any(|a| a.provider == p)
        {
            return Err(if loc.is_english() {
                format!("\"{}\" is already connected", ai_provider_label(loc, p))
            } else {
                format!("「{}」已在连接列表中，无需重复添加", p.label())
            });
        }

        let alias = if d.alias.trim().is_empty() {
            ai_provider_label(loc, p).to_string()
        } else {
            d.alias.trim().to_string()
        };
        let site_url = if p.is_relay() {
            let norm = normalize_relay_site_url(&d.site_url);
            if norm.is_empty() {
                return Err(l_loc(
                    loc,
                    "请填写中转站地址（如 https://api.example.com）",
                    "Please enter a relay URL (e.g., https://api.example.com)",
                )
                .into());
            }
            norm
        } else if p == AiProvider::GeminiWeb {
            d.site_url.trim().to_string()
        } else {
            String::new()
        };

        let (slot, secret) = if p.accepts_secret() {
            if !d.api_key.trim().is_empty() {
                let cleaned = validate_provider_secret(p, &d.api_key)?;
                let reuse_slot = editing_existing
                    .map(|a| a.secret_slot.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| generate_unique_id("slot"));
                (reuse_slot, Some(cleaned))
            } else if let Some(prev) = editing_existing.filter(|a| !a.secret_slot.is_empty()) {
                (prev.secret_slot.clone(), None)
            } else if p.secret_optional() {
                (String::new(), None)
            } else {
                return Err(ai_provider_missing_secret(loc, p).into());
            }
        } else {
            (String::new(), None)
        };

        let id = editing_existing
            .map(|a| a.id.clone())
            .unwrap_or_else(|| {
                if p.is_local() {
                    format!("local-{:?}", p).to_ascii_lowercase()
                } else {
                    generate_unique_id("ai")
                }
            });
        let enabled = editing_existing.is_none_or(|a| a.enabled);

        Ok((
            AiAccount {
                id,
                provider: p,
                alias,
                enabled,
                accent: d.accent,
                region: d.region,
                relay_flavor: d.relay_flavor,
                site_url,
                allow_http: d.allow_http,
                secret_slot: slot,
                target_balance: d.target_balance.max(1) as f64,
                selected_window_label: editing_existing
                    .map(|a| a.selected_window_label.clone())
                    .unwrap_or_default(),
            },
            secret,
            editing_existing.is_some(),
        ))
    }

    fn render_ai_connected_accounts_body(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let ref_lbl = if self.ai_quota_snap.refreshing {
            l_loc(loc, "同步中…", "Syncing…")
        } else {
            l_loc(loc, "刷新用量", "Refresh")
        };
        let mut refresh_clicked = false;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(l_loc(loc, "已连接账号列表", "Connected Accounts"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!self.ai_quota_snap.refreshing, |ui| {
                        themed_chip_button(ui, ref_lbl, false, pal)
                    })
                    .inner
                    .clicked()
                {
                    refresh_clicked = true;
                }
            });
        });
        self.render_ai_connected_accounts_rows(ui, pal, settings, flags);
        if refresh_clicked && !self.ai_quota_snap.refreshing {
            flags.extra_commands.push(StageCommand::RefreshAiQuota);
        }
    }

    fn render_ai_connected_accounts_rows(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let total = settings.ai_quota.accounts.len();
        let verifying = self.ai_quota_draft.verify_rx.is_some();
        let snap_map = self.ai_quota_snap.clone();
        let current_id = settings
            .ai_quota
            .accounts
            .iter()
            .filter(|account| account.enabled)
            .find(|account| account.id == settings.ai_quota.selected_account_id)
            .or_else(|| settings.ai_quota.accounts.iter().find(|account| account.enabled))
            .map(|account| account.id.clone());

        let mut move_op: Option<(usize, usize)> = None;
        let mut remove_idx: Option<usize> = None;
        let mut select_id: Option<String> = None;
        let mut edit_acc: Option<AiAccount> = None;
        let mut enabled_changed = false;

        for (idx, acc) in settings.ai_quota.accounts.iter_mut().enumerate() {
            let is_selected = current_id.as_deref() == Some(acc.id.as_str());
            let st = snap_map.statuses.get(&acc.id);
            let accent_open =
                self.ai_quota_draft.accent_expanded_id.as_deref() == Some(acc.id.as_str());

            egui::Frame::NONE
                .fill(pal.subtle_bg)
                .corner_radius(9.0)
                .stroke(Stroke::new(
                    if is_selected { 1.15 } else { 0.8_f32 },
                    if is_selected {
                        pal.caramel
                    } else {
                        pal.row_divider
                    },
                ))
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let eff = acc.effective_rgb();
                        let (dot, dot_resp) =
                            ui.allocate_exact_size(Vec2::splat(14.0), Sense::click());
                        ui.painter().circle_filled(
                            dot.center(),
                            4.5,
                            Color32::from_rgb(eff[0], eff[1], eff[2]),
                        );
                        if accent_open || dot_resp.hovered() {
                            ui.painter().circle_stroke(
                                dot.center(),
                                6.5,
                                Stroke::new(1.1_f32, pal.caramel),
                            );
                        }
                        if dot_resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.ai_quota_draft.accent_expanded_id = if accent_open {
                                None
                            } else {
                                Some(acc.id.clone())
                            };
                        }
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(acc.display_name())
                                    .font(sfont(TypeRole::Headline))
                                    .color(pal.text),
                            )
                            .truncate(),
                        );
                        status_pill(ui, ai_provider_label(loc, acc.provider), pal.muted, pal.control_bg);
                        if is_selected {
                            status_pill(ui, l_loc(loc, "当前显示", "Active"), pal.sage, pal.sage_soft);
                        }
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format_account_row_status(loc, acc, st))
                                .font(sfont(TypeRole::Footnote))
                                .color(pal.muted),
                        )
                        .truncate(),
                    );

                    ui.add_enabled_ui(!verifying, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if animated_switch(
                                ui,
                                egui::Id::new(("ai_acc_sw", &acc.id)),
                                &mut acc.enabled,
                                pal.caramel,
                                pal,
                            ) {
                                enabled_changed = true;
                                flags.settings_changed = true;
                                flags.ai_quota_changed = true;
                            }
                            if acc.enabled
                                && !is_selected
                                && themed_chip_button(
                                    ui,
                                    l_loc(loc, "设为当前", "Set Active"),
                                    false,
                                    pal,
                                )
                                .clicked()
                            {
                                select_id = Some(acc.id.clone());
                            }
                            if themed_chip_button(ui, l_loc(loc, "编辑", "Edit"), false, pal).clicked() {
                                edit_acc = Some(acc.clone());
                            }
                            if themed_chip_button(
                                ui,
                                l_loc(loc, "换色", "Color"),
                                accent_open,
                                pal,
                            )
                            .clicked()
                            {
                                self.ai_quota_draft.accent_expanded_id = if accent_open {
                                    None
                                } else {
                                    Some(acc.id.clone())
                                };
                            }
                            if idx > 0 && themed_chip_button(ui, "↑", false, pal).clicked() {
                                move_op = Some((idx, idx - 1));
                            }
                            if idx + 1 < total && themed_chip_button(ui, "↓", false, pal).clicked()
                            {
                                move_op = Some((idx, idx + 1));
                            }
                            let rm_key = format!("ai-rm-{}", acc.id);
                            if self.confirm_danger_chip(
                                ui,
                                &rm_key,
                                l_loc(loc, "移除", "Remove"),
                                l_loc(loc, "确认移除？", "Confirm?"),
                                pal,
                            ) {
                                remove_idx = Some(idx);
                            }
                        });
                    });

                    if accent_open {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(l_loc(loc, "进度颜色", "Accent Color"))
                                    .font(sfont(TypeRole::Footnote))
                                    .color(pal.muted),
                            );
                            ui.add_enabled_ui(!verifying, |ui| {
                                if render_ai_accent_dots(ui, acc.provider, &mut acc.accent, pal) {
                                    flags.settings_changed = true;
                                }
                            });
                        });
                    }
                });
            ui.add_space(4.0);
        }

        if enabled_changed {
            settings.ai_quota.sanitize();
        }
        if let Some(target_acc) = edit_acc {
            self.ai_quota_draft.start_editing(&target_acc);
        }
        if let Some(id) = select_id {
            settings.ai_quota.selected_account_id = id;
            flags.settings_changed = true;
        }
        if let Some((from, to)) = move_op {
            settings.ai_quota.accounts.swap(from, to);
            flags.settings_changed = true;
        }
        if let Some(rm) = remove_idx {
            let removed = settings.ai_quota.accounts.remove(rm);
            delete_ai_secret(&removed.secret_slot);
            if self.ai_quota_draft.editing_account_id.as_deref() == Some(removed.id.as_str()) {
                self.ai_quota_draft.editing_account_id = None;
                self.ai_quota_draft.composer_open = false;
            }
            if self.ai_quota_draft.accent_expanded_id.as_deref() == Some(removed.id.as_str()) {
                self.ai_quota_draft.accent_expanded_id = None;
            }
            settings.ai_quota.sanitize();
            flags.settings_changed = true;
            flags.ai_quota_changed = true;
            flags.save_now = true;
        }
    }

    #[allow(dead_code)]
    fn render_ai_connected_accounts_card(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let ref_lbl = if self.ai_quota_snap.refreshing {
            l_loc(loc, "同步中…", "Syncing…")
        } else {
            l_loc(loc, "刷新用量", "Refresh")
        };
        let mut refresh_clicked = false;
        settings_card_with_action(
            ui,
            pal,
            l_loc(loc, "已连接账号列表", "Connected Accounts"),
            None,
            Some((ref_lbl, &mut refresh_clicked)),
            |ui| {
                self.render_ai_connected_accounts_rows(ui, pal, settings, flags);
            },
        );
        if refresh_clicked && !self.ai_quota_snap.refreshing {
            flags.extra_commands.push(StageCommand::RefreshAiQuota);
        }
    }
}

fn commit_account_to_settings(settings: &mut Settings, mut acc: AiAccount, is_edit: bool) {
    if is_edit {
        if let Some(existing) = settings
            .ai_quota
            .accounts
            .iter_mut()
            .find(|a| a.id == acc.id)
        {
            if acc.selected_window_label.is_empty() {
                acc.selected_window_label = existing.selected_window_label.clone();
            }
            *existing = acc;
        } else {
            settings.ai_quota.accounts.push(acc);
        }
    } else {
        settings.ai_quota.selected_account_id = acc.id.clone();
        settings.ai_quota.accounts.push(acc);
    }
}

fn summarize_snapshot_inline(loc: AppLocale, snap: &AiAccountSnapshot) -> String {
    if let Some(w) = snap.windows.first() {
        return if loc.is_english() {
            format!("{} {:.0}% left", w.label, w.remaining_pct)
        } else {
            format!("{}剩余 {:.0}%", w.label, w.remaining_pct)
        };
    }
    if let Some(wal) = &snap.wallet {
        if wal.unlimited {
            return l_loc(loc, "无限额度", "Unlimited").into();
        }
        return if loc.is_english() {
            format!("Balance {}", format_money(&wal.currency_symbol, wal.remaining))
        } else {
            format!("余额 {}", format_money(&wal.currency_symbol, wal.remaining))
        };
    }
    if let Some(tok) = &snap.local_tokens {
        return if loc.is_english() {
            format!("Today {} Tokens", format_compact_tokens(tok.today_tokens))
        } else {
            format!("今日 {} Tokens", format_compact_tokens(tok.today_tokens))
        };
    }
    snap.plan.clone()
}

fn format_account_row_status(
    loc: AppLocale,
    acc: &AiAccount,
    st: Option<&AiAccountStatus>,
) -> String {
    if !acc.enabled {
        return l_loc(loc, "已暂停监控", "Paused").into();
    }
    match st {
        None | Some(AiAccountStatus::Loading) => {
            l_loc(loc, "正在同步额度…", "Syncing quota…").into()
        }
        Some(AiAccountStatus::Error(err)) => {
            if loc.is_english() {
                format!("Sync failed: {err}")
            } else {
                format!("同步失败：{err}")
            }
        }
        Some(AiAccountStatus::Live(snap)) | Some(AiAccountStatus::Stale { snapshot: snap, .. }) => {
            let mut parts = Vec::new();
            if !snap.plan.is_empty() {
                parts.push(snap.plan.clone());
            }
            for w in snap.windows.iter().take(4) {
                parts.push(format!("{} {:.0}%", w.label, w.remaining_pct));
            }
            if let Some(wal) = &snap.wallet {
                if wal.unlimited {
                    parts.push(l_loc(loc, "无限额度", "Unlimited").into());
                } else if loc.is_english() {
                    parts.push(format!(
                        "Avail. {}",
                        format_money(&wal.currency_symbol, wal.remaining)
                    ));
                } else {
                    parts.push(format!(
                        "可用 {}",
                        format_money(&wal.currency_symbol, wal.remaining)
                    ));
                }
            }
            if let Some(tok) = &snap.local_tokens {
                if loc.is_english() {
                    parts.push(format!(
                        "Today {} / 7d {} Tokens",
                        format_compact_tokens(tok.today_tokens),
                        format_compact_tokens(tok.week_tokens)
                    ));
                } else {
                    parts.push(format!(
                        "今日 {} / 七日 {} Tokens",
                        format_compact_tokens(tok.today_tokens),
                        format_compact_tokens(tok.week_tokens)
                    ));
                }
            }
            if let Some(AiAccountStatus::Stale { reason, .. }) = st {
                parts.push(format!("({reason})"));
            }
            parts.join(" · ")
        }
    }
}

/// 紧凑 8 色点 `AiAccent` 选择器（首点为「默认品牌色」，激活态带同色外环与高对比纯白内勾/内环，总宽 < 235pt 绝不越界）。
fn render_ai_accent_dots(
    ui: &mut egui::Ui,
    provider: AiProvider,
    value: &mut AiAccent,
    pal: &SettingsPalette,
) -> bool {
    let loc = active_locale(ui.ctx());
    let mut changed = false;
    let mut hovered_accent: Option<AiAccent> = None;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.5;
        for accent in AiAccent::ALL {
            let rgb = accent.rgb(provider);
            let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let selected = *value == accent;
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::RadioButton,
                    ui.is_enabled(),
                    selected,
                    ai_accent_label(loc, accent),
                )
            });
            if resp.hovered() {
                hovered_accent = Some(accent);
            }
            if resp.clicked() && ui.is_enabled() && !selected {
                *value = accent;
                changed = true;
            }
            if ui.is_rect_visible(rect) {
                let c = rect.center();
                let painter = ui.painter();
                if selected {
                    painter.circle_stroke(c, 7.8, Stroke::new(1.3_f32, fill));
                    painter.circle_filled(c, 5.9, fill);
                    let chk = [
                        c + Vec2::new(-2.1, 0.1),
                        c + Vec2::new(-0.5, 1.7),
                        c + Vec2::new(2.3, -1.6),
                    ];
                    painter.add(egui::Shape::line(
                        chk.iter().map(|p| *p + Vec2::new(0.0, 0.5)).collect(),
                        Stroke::new(1.55_f32, Color32::from_black_alpha(68)),
                    ));
                    painter.add(egui::Shape::line(
                        chk.to_vec(),
                        Stroke::new(1.45_f32, Color32::WHITE),
                    ));
                } else {
                    let r = if resp.hovered() { 5.7 } else { 5.0 };
                    if accent == AiAccent::Brand {
                        painter.circle_stroke(c, r + 1.6, Stroke::new(0.9_f32, pal.border));
                    }
                    painter.circle_filled(c, r, fill);
                    painter.circle_stroke(c, r, Stroke::new(0.75_f32, Color32::from_black_alpha(26)));
                }
                if resp.has_focus() {
                    painter.circle_stroke(c, 8.4, Stroke::new(1.2_f32, pal.caramel));
                }
            }
            if ui.is_enabled() {
                resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
        }
        ui.add_space(3.0);
        let active_label = ai_accent_label(loc, hovered_accent.unwrap_or(*value));
        ui.label(
            egui::RichText::new(active_label)
                .font(sfont(TypeRole::Footnote))
                .color(if hovered_accent.is_some() {
                    pal.text
                } else {
                    pal.muted
                }),
        );
    });

    changed
}
