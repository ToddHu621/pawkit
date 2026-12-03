//! CalDAV calendar account connection modal, credential verification, and save helpers.

use super::{card_divider, setting_control_row, SettingsBookUi, SettingsSyncFlags};
use crate::ui::theme::{
    settings_dropdown, settings_primary_button, status_pill, themed_chip_button, SettingsPalette,
};
use eframe::egui::{self, Id};
use pawkit_plugin_calendar::caldav::{self, CalDavAccountConfig, CalDavProvider};
use std::sync::mpsc::{self, Receiver, TryRecvError};

struct CheckedCalendar {
    config: CalDavAccountConfig,
    password: String,
    event_count: usize,
}

struct CalendarAccountDraft {
    config: CalDavAccountConfig,
    password: String,
    response: Option<Receiver<Result<CheckedCalendar, String>>>,
    error: Option<String>,
    saved_password_cache: Option<(String, bool)>,
}

fn draft_server_url(config: &CalDavAccountConfig) -> &str {
    if config.provider.custom_server() {
        config.server_url.as_deref().unwrap_or("")
    } else {
        ""
    }
}

impl CalendarAccountDraft {
    fn has_saved_password(&mut self) -> bool {
        let server_url = draft_server_url(&self.config);
        let username = self.config.username.trim();
        if username.is_empty()
            || caldav::secrets::normalize_endpoint_scope(self.config.provider, server_url)
                .is_empty()
        {
            self.saved_password_cache = None;
            return false;
        }
        let key = caldav::secrets::credential_key(self.config.provider, server_url, username);
        if let Some((cached_key, cached_val)) = &self.saved_password_cache {
            if cached_key == &key {
                return *cached_val;
            }
        }
        let val = caldav::secrets::has_password(self.config.provider, server_url, username);
        self.saved_password_cache = Some((key, val));
        val
    }
}

pub(super) struct CalendarConnectionUi {
    saved: Option<CalDavAccountConfig>,
    draft: Option<CalendarAccountDraft>,
    status: Option<(bool, String)>,
}

impl SettingsBookUi {
    pub(super) fn render_calendar_account(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        flags: &mut SettingsSyncFlags,
    ) {
        if ui.input(|input| input.viewport().close_requested()) {
            self.calendar_connection = None;
            return;
        }
        let mut state = self.calendar_connection.take().unwrap_or_else(|| CalendarConnectionUi {
            saved: caldav::load_config().filter(CalDavAccountConfig::is_ready),
            draft: None,
            status: None,
        });
        card_divider(ui, pal);
        let summary = state.saved.as_ref().map_or_else(
            || "还未连接账号，只读取你授权的日程。".to_owned(),
            |config| format!("已连接 {} · 只读同步", config.provider.label()),
        );
        setting_control_row(ui, "日历账号", &summary, pal, |ui| {
            let label = if state.saved.is_some() { "修改连接" } else { "连接日历账号" };
            if themed_chip_button(ui, label, false, pal).clicked() {
                state.draft = Some(CalendarAccountDraft {
                    config: state.saved.clone().unwrap_or(CalDavAccountConfig {
                        enabled: true, provider: CalDavProvider::Feishu, username: String::new(),
                        server_url: None, discovered_href: None,
                    }),
                    password: String::new(), response: None, error: None,
                    saved_password_cache: None,
                });
            }
            if state.saved.is_some() && self.confirm_danger_chip(ui, "calendar-disconnect", "断开", "确认断开？", pal) {
                match caldav::clear_config() {
                    Ok(()) => {
                        if let Some(previous) = state.saved.take() {
                            caldav::secrets::delete_password(
                                previous.provider,
                                previous.server_url.as_deref().unwrap_or(""),
                                &previous.username,
                            );
                        }
                        state.status = Some((true, "已断开账号同步，本机日程保留。".into()));
                        pawkit_plugin_calendar::notify_caldav_config_changed();
                        flags.calendar_changed = true;
                    }
                    Err(err) => state.status = Some((false, err)),
                }
            }
        });
        if let Some((ok, message)) = &state.status {
            ui.add(egui::Label::new(egui::RichText::new(message).color(if *ok { pal.sage } else { pal.coral })).wrap());
        }
        if let Some(mut draft) = state.draft.take() {
            let ctx = ui.ctx().clone();
            let dialog = egui::Modal::new(Id::new("calendar_connection_modal")).show(&ctx, |ui| {
                ui.set_style(super::settings_scoped_style(&ui.style(), pal));
                ui.set_width((ctx.screen_rect().width() - 48.0).clamp(220.0, 476.0));
                ui.heading("连接日历账号");
                ui.label("从所选平台读取日程，专用密码保存在此电脑上。");
                let busy = draft.response.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    let providers: Vec<_> = CalDavProvider::ALL.into_iter().map(|provider| (provider, provider.short_label())).collect();
                    if settings_dropdown(ui, "calendar_provider", &mut draft.config.provider, &providers, 168.0, pal) {
                        draft.error = None;
                        draft.password.clear();
                        draft.saved_password_cache = None;
                    }
                    if draft.config.provider.custom_server() {
                        ui.label("日历服务器地址");
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    draft.config.server_url.get_or_insert_with(String::new),
                                )
                                .desired_width(ui.available_width())
                                .hint_text("https://calendar.example.com"),
                            )
                            .changed()
                        {
                            draft.error = None;
                            draft.saved_password_cache = None;
                        }
                    }
                    ui.label("用户名或邮箱");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut draft.config.username)
                                .desired_width(ui.available_width()),
                        )
                        .changed()
                    {
                        draft.error = None;
                        draft.saved_password_cache = None;
                    }
                    let has_saved_password = draft.has_saved_password();
                    ui.horizontal(|ui| {
                        ui.label("日历专用密码");
                        if has_saved_password {
                            status_pill(ui, "已保存", pal.sage, pal.sage_soft);
                        }
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.password)
                            .password(true)
                            .desired_width(ui.available_width())
                            .hint_text(if has_saved_password {
                                "留空使用已保存的密码"
                            } else {
                                "输入日历专用密码"
                            }),
                    );
                    if themed_chip_button(ui, "从剪贴板填入", false, pal).clicked() {
                        match read_system_clipboard_text().and_then(|value| caldav::parse_paste(&value)) {
                            Some((username, password)) => {
                                draft.config.username = username;
                                draft.password = password;
                                draft.error = None;
                                draft.saved_password_cache = None;
                            }
                            None => draft.error = Some("没找到带「用户名」和「密码」的内容，可以手动输入。".into()),
                        }
                    }
                    egui::CollapsingHeader::new("专用密码获取说明").show(ui, |ui| {
                        for step in draft.config.provider.guide() {
                            ui.add(egui::Label::new(step).wrap());
                        }
                    });
                });
                if let Some(error) = &draft.error {
                    ui.add(egui::Label::new(egui::RichText::new(error).color(pal.coral)).wrap());
                }
                ui.horizontal_wrapped(|ui| {
                    if busy {
                        ui.spinner();
                        ui.label("正在检查日历连接…");
                    }
                    let submit = ui.add_enabled_ui(!busy, |ui| {
                        settings_primary_button(ui, "测试并保存", None, pal).clicked()
                    }).inner;
                    let cancel = themed_chip_button(ui, "取消", false, pal).clicked();
                    (submit, cancel)
                }).inner
            });
            if !dialog.should_close() && !dialog.inner.1 {
                if dialog.inner.0 {
                    start_calendar_check(&mut draft, &ctx);
                }
                let outcome = draft.response.as_ref().and_then(|rx| match rx.try_recv() {
                    Ok(result) => Some(result),
                    Err(TryRecvError::Disconnected) => Some(Err("连接检查提前结束，请重试。".into())),
                    Err(TryRecvError::Empty) => None,
                });
                if let Some(result) = outcome {
                    draft.response = None;
                    match result.and_then(|checked| save_checked_calendar(checked, state.saved.as_ref())) {
                        Ok((config, count)) => {
                            state.saved = Some(config);
                            let note = if count == 0 {
                                "连接成功，近期暂无日程。".into()
                            } else {
                                format!("连接成功，已读取 {count} 条近期日程。")
                            };
                            state.status = Some((true, note));
                            pawkit_plugin_calendar::notify_caldav_config_changed();
                            flags.calendar_changed = true;
                            ui.ctx().request_repaint();
                        }
                        Err(error) => {
                            draft.error = Some(error);
                            state.draft = Some(draft);
                        }
                    }
                } else {
                    state.draft = Some(draft);
                }
            }
        }
        self.calendar_connection = Some(state);
    }
}

fn start_calendar_check(draft: &mut CalendarAccountDraft, ctx: &egui::Context) {
    let mut config = draft.config.clone();
    config.username = config.username.trim().to_owned();
    if config.username.is_empty() {
        draft.error = Some("请先填写日历账号的用户名或邮箱。".into());
        return;
    }
    config.enabled = true;
    config.discovered_href = None;
    if config.provider.custom_server() {
        config.server_url = config.server_url.as_deref().and_then(caldav::normalize_server);
        if config.server_url.is_none() {
            draft.error = Some("请输入有效的 HTTPS 日历服务器地址。".into());
            return;
        }
    } else {
        config.server_url = None;
    }

    draft.error = None;
    let password_draft = draft.password.clone();
    let (send, receive) = mpsc::channel();
    let redraw = ctx.clone();
    let viewport = ctx.viewport_id();
    match std::thread::Builder::new().name("calendar-settings-verify".into()).spawn(move || {
        let result = (|| {
            let server_url = config.server_url.as_deref().unwrap_or("");
            let password = if password_draft.is_empty() {
                caldav::secrets::load_password(config.provider, server_url, &config.username)
                    .map_err(|_| "请填写此账号的日历专用密码。".to_owned())?
            } else { password_draft };
            let (href, events) = caldav::test_and_fetch(&config, &password)?;
            config.discovered_href = href;
            Ok(CheckedCalendar { config, password, event_count: events.len() })
        })();
        let _ = send.send(result);
        redraw.request_repaint_of(viewport);
    }) {
        Ok(_) => draft.response = Some(receive),
        Err(_) => draft.error = Some("暂时无法启动连接检查，请重试。".into()),
    }
}

fn save_checked_calendar(checked: CheckedCalendar, previous: Option<&CalDavAccountConfig>) -> Result<(CalDavAccountConfig, usize), String> {
    let CheckedCalendar { config, password, event_count } = checked;
    let username = &config.username;
    let server_url = config.server_url.as_deref().unwrap_or("");
    let previous_password =
        caldav::secrets::load_password(config.provider, server_url, username).ok();
    caldav::secrets::save_password(config.provider, server_url, username, &password)?;
    if let Err(error) = caldav::save_config(&config) {
        if let Some(old) = previous_password {
            let _ = caldav::secrets::save_password(config.provider, server_url, username, &old);
        } else {
            caldav::secrets::delete_password(config.provider, server_url, username);
        }
        return Err(error);
    }
    if let Some(old) = previous.filter(|old| {
        let old_server = old.server_url.as_deref().unwrap_or("");
        caldav::secrets::credential_key(old.provider, old_server, &old.username)
            != caldav::secrets::credential_key(config.provider, server_url, username)
    }) {
        caldav::secrets::delete_password(
            old.provider,
            old.server_url.as_deref().unwrap_or(""),
            &old.username,
        );
    }
    Ok((config, event_count))
}

#[cfg(windows)]
fn read_system_clipboard_text() -> Option<String> {
    use windows::Win32::Foundation::{HGLOBAL, HWND};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    let format = CF_UNICODETEXT.0 as u32;
    unsafe {
        if IsClipboardFormatAvailable(format).is_err() {
            return None;
        }
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let result = (|| {
            let handle = HGLOBAL(GetClipboardData(format).ok()?.0);
            let byte_len = GlobalSize(handle);
            if byte_len < 2 || byte_len > 256 * 1024 {
                return None;
            }
            let ptr = GlobalLock(handle).cast::<u16>();
            if ptr.is_null() {
                return None;
            }
            let max_u16 = byte_len / 2;
            let raw = std::slice::from_raw_parts(ptr, max_u16);
            let nul_pos = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            let text = String::from_utf16_lossy(&raw[..nul_pos]);
            let _ = GlobalUnlock(handle);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(not(windows))]
fn read_system_clipboard_text() -> Option<String> {
    None
}
