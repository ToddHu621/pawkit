//! 邮箱验证码分页：真实连接态反馈、未配置引导、防窥验证码大卡与最近收件箱列表。

use super::tab_helpers::{
    fit_single_line_galley, island_pill_btn_role, paint_empty_illustration, EmptyIllustration,
};
use super::*;
use crate::assist::mail_otp::{mask_otp_code, MailConnectionPhase, MailPreviewItem};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::island_paint;
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

fn paint_mail_label(
    ui: &mut egui::Ui,
    text: &str,
    role: TypeRole,
    weight: Weight,
    color: Color32,
    s: f32,
) {
    let rich = egui::RichText::new(text)
        .font(tfont_w(Surface::Panel, role, weight, s))
        .color(color);
    ui.add(egui::Label::new(rich).truncate());
}

fn paint_wrapped_mail_text(
    ui: &mut egui::Ui,
    text: &str,
    role: TypeRole,
    weight: Weight,
    color: Color32,
    max_rows: usize,
) {
    let s = active_drawer_scale(ui.ctx());
    let wrap_w = ui.available_width().max(120.0);
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat::simple(tfont_w(Surface::Panel, role, weight, s), color),
    );
    job.wrap.max_width = wrap_w;
    job.wrap.max_rows = max_rows;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    paint_crisp_galley(ui.painter(), rect.min, galley, color);
}

fn format_mail_relative_time(received_unix: i64, now: DateTime<Local>, loc: AppLocale) -> String {
    if received_unix <= 0 {
        return String::new();
    }
    let diff = now.timestamp() - received_unix;
    if diff < 60 {
        l_loc(loc, "刚刚", "Now").into()
    } else if diff < 3600 {
        if loc.is_english() {
            format!("{}m ago", diff / 60)
        } else {
            format!("{}分钟前", diff / 60)
        }
    } else if diff < 86_400 {
        if loc.is_english() {
            format!("{}h ago", diff / 3600)
        } else {
            format!("{}小时前", diff / 3600)
        }
    } else if let Some(dt) = DateTime::from_timestamp(received_unix, 0) {
        let local = dt.with_timezone(&Local);
        if local.date_naive() == now.date_naive() {
            local.format("%H:%M").to_string()
        } else {
            local.format("%m-%d").to_string()
        }
    } else {
        String::new()
    }
}

const MAIL_OTP_MASK_AFTER_SECS: i64 = 60;

fn replace_otp_code_with_mask(text: &str, code: &str) -> String {
    if code.is_empty() || !text.contains(code) {
        return text.to_owned();
    }
    text.replace(code, &mask_otp_code(code))
}

/// 对最近邮件列表主题行应用与主验证码卡片一致的防窥打码策略：
/// - 若 `recent_otps` 中存在同验证码的活跃记录，严格跟随其 `is_masked()`（已复制或到达满 60 秒）；
/// - 否则按邮件收信时间是否已满 60 秒（或时间戳缺失）自动打码。
pub(crate) fn mask_mail_subject_for_display(
    subject: &str,
    otp_code: Option<&str>,
    received_unix: i64,
    recent_otps: &[OtpDelivery],
    now_ts: i64,
) -> String {
    let Some(code) = otp_code.map(str::trim).filter(|c| !c.is_empty()) else {
        return subject.to_owned();
    };
    let should_mask = match recent_otps.iter().find(|otp| otp.code == code) {
        Some(otp) => otp.is_masked(),
        None => {
            received_unix <= 0
                || now_ts.saturating_sub(received_unix) >= MAIL_OTP_MASK_AFTER_SECS
        }
    };
    if should_mask {
        replace_otp_code_with_mask(subject, code)
    } else {
        subject.to_owned()
    }
}

impl PawPanelState {
    // -----------------------------------------------------------------
    // 4. 邮箱验证码页（真实状态条 + 防窥验证码大卡 + 最近收件箱列表）
    // -----------------------------------------------------------------
    pub(super) fn render_tab_mail(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let loc = active_locale(ui.ctx());
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let dom = island_paint::page_domain_colors(PawTab::Mail, &skin);
        let mail_snap = active_mail_status(ui.ctx());
        let snap_phase = mail_snap.as_ref().map(|snap| snap.phase);
        let enabled = body.settings.mail_otp.enabled;
        let email = body.settings.mail_otp.email.trim();

        // 1. 未启用 / 未填邮箱 / 待配置：明确引导去设置，绝不误报绿色对勾
        if !enabled
            || (email.is_empty() && body.recent_otps.is_empty())
            || (body.recent_otps.is_empty()
                && matches!(
                    snap_phase,
                    Some(MailConnectionPhase::Disabled | MailConnectionPhase::NeedsConfig)
                ))
        {
            let title = if !enabled {
                l_loc(
                    loc,
                    "开启后自动守望验证码与最新邮件",
                    "Auto-watch OTPs & latest mail",
                )
            } else if email.is_empty() {
                l_loc(loc, "还没填好收信邮箱", "No email address set")
            } else {
                l_loc(loc, "邮箱尚未完成授权配置", "Email authorization needed")
            };
            let detail = if !enabled {
                l_loc(
                    loc,
                    "在设置填好邮箱与客户端授权码，收到的验证码自动提取并 60 秒打码",
                    "Add email & app password in Settings; codes auto-extract and mask in 60s",
                )
            } else if email.is_empty() {
                l_loc(
                    loc,
                    "开启后自动守望验证码与最新邮件，请先填写邮箱地址和授权码",
                    "Add your email address and app password in Settings first",
                )
            } else if loc.is_english() {
                mail_snap
                    .as_ref()
                    .map(|snap| snap.resolved_detail().trim())
                    .filter(|text| !text.is_empty() && text.is_ascii())
                    .unwrap_or("Finish email auth & test connection in Settings")
            } else {
                mail_snap
                    .as_ref()
                    .map(|snap| snap.resolved_detail().trim())
                    .filter(|text| !text.is_empty() && *text != "未启用邮箱验证码监听")
                    .unwrap_or("开启后自动守望验证码与最新邮件，请先完成授权码配置并测试连接")
            };

            ui.add_space(4.0 * s);
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: (8.0 * s) as i8,
                    right: (6.0 * s) as i8,
                    top: (2.0 * s) as i8,
                    bottom: (6.0 * s) as i8,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0 * s;
                    paint_mail_label(ui, title, TypeRole::Headline, Weight::Bold, skin.text_primary, s);
                    paint_wrapped_mail_text(
                        ui,
                        detail,
                        TypeRole::Footnote,
                        Weight::Regular,
                        skin.text_muted,
                        3,
                    );
                    ui.add_space(2.0 * s);
                    let btn_h = (25.0 * s).clamp(22.5, 29.0);
                    if island_pill_btn_role(
                        ui,
                        "mail_setup_cta",
                        l_loc(loc, "绑定邮箱", "Link Mail"),
                        TypeRole::Callout,
                        Weight::Medium,
                        btn_h,
                        13.0 * s,
                        dom.accent_pill_bg,
                        dom.accent_pill_hover,
                        dom.accent_pill_fg,
                        s,
                    )
                    .clicked()
                    {
                        out.commands
                            .push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                        *close_now = true;
                    }
                });
            ui.add_space(4.0 * s);
            return;
        }

        // 2. 连接异常：醒目红/琥珀提示 + 完整折行报错 + 重试/检查设置双按钮
        if matches!(snap_phase, Some(MailConnectionPhase::Error)) {
            let snap = mail_snap.as_ref();
            let heading = if loc.is_english() {
                snap.map(|st| st.badge_text.trim())
                    .filter(|t| !t.is_empty() && t.is_ascii())
                    .unwrap_or("Mail Connection Error")
            } else {
                snap.map(|st| st.badge_text.trim())
                    .filter(|t| !t.is_empty())
                    .unwrap_or("邮箱连接异常")
            };
            let err_detail = if loc.is_english() {
                snap.map(|st| st.resolved_detail().trim())
                    .filter(|t| !t.is_empty() && t.is_ascii())
                    .unwrap_or("Failed to connect. Check network or app password.")
            } else {
                snap.map(|st| st.resolved_detail().trim())
                    .filter(|t| !t.is_empty())
                    .unwrap_or("连接邮箱失败，请检查网络连接或客户端授权码设置。")
            };
            let err_col = ensure_contrast_over(skin.coral, skin.surface, 4.5);

            ui.add_space(3.0 * s);
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: (6.0 * s) as i8,
                    right: (6.0 * s) as i8,
                    top: (2.0 * s) as i8,
                    bottom: (4.0 * s) as i8,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.5 * s;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * s;
                        let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0 * s), Sense::hover());
                        ui.painter().circle_filled(dr.center(), 3.6 * s, err_col);
                        paint_mail_label(ui, heading, TypeRole::Headline, Weight::Bold, err_col, s);
                    });

                    egui::Frame::NONE
                        .fill(dom.card_bg)
                        .corner_radius(9.0 * s)
                        .stroke(Stroke::new(
                            (1.0_f32 * s).max(1.0_f32),
                            mix_rgb(dom.card_bg, err_col, 0.45),
                        ))
                        .inner_margin(egui::Margin::symmetric((9.0 * s) as i8, (6.0 * s) as i8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            paint_wrapped_mail_text(
                                ui,
                                err_detail,
                                TypeRole::Footnote,
                                Weight::Regular,
                                skin.text_secondary,
                                4,
                            );
                        });

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * s;
                        let btn_h = (23.5 * s).clamp(21.5, 27.0);
                        if island_pill_btn_role(
                            ui,
                            "mail_error_retry",
                            l_loc(loc, "重试", "Retry"),
                            TypeRole::Footnote,
                            Weight::Medium,
                            btn_h,
                            12.0 * s,
                            dom.accent_pill_bg,
                            dom.accent_pill_hover,
                            dom.accent_pill_fg,
                            s,
                        )
                        .clicked()
                        {
                            out.commands.push(StageCommand::PollMailNow);
                        }
                        if island_pill_btn_role(
                            ui,
                            "mail_error_settings",
                            l_loc(loc, "检查设置", "Settings"),
                            TypeRole::Footnote,
                            Weight::Medium,
                            btn_h,
                            12.0 * s,
                            dom.chip_bg,
                            dom.chip_hover,
                            skin.text_primary,
                            s,
                        )
                        .clicked()
                        {
                            out.commands
                                .push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                            *close_now = true;
                        }
                    });
                });
            return;
        }

        // 3. 正在连接/测试中：柔和琥珀状态 + 去设置
        if matches!(snap_phase, Some(MailConnectionPhase::Testing)) {
            let detail = if loc.is_english() {
                mail_snap
                    .as_ref()
                    .map(|snap| snap.resolved_detail().trim())
                    .filter(|t| !t.is_empty() && t.is_ascii())
                    .unwrap_or("Connecting securely to sync your inbox")
            } else {
                mail_snap
                    .as_ref()
                    .map(|snap| snap.resolved_detail().trim())
                    .filter(|t| !t.is_empty())
                    .unwrap_or("正在通过加密通道连接收件箱并同步最新邮件")
            };

            ui.add_space(4.0 * s);
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: (8.0 * s) as i8,
                    right: (6.0 * s) as i8,
                    top: (3.0 * s) as i8,
                    bottom: (6.0 * s) as i8,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0 * s;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * s;
                        let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0 * s), Sense::hover());
                        ui.painter().circle_filled(dr.center(), 3.6 * s, dom.warn_accent);
                        paint_mail_label(
                            ui,
                            l_loc(loc, "正在连接邮箱…", "Connecting…"),
                            TypeRole::Headline,
                            Weight::Bold,
                            skin.text_primary,
                            s,
                        );
                    });
                    paint_wrapped_mail_text(
                        ui,
                        detail,
                        TypeRole::Footnote,
                        Weight::Regular,
                        skin.text_muted,
                        3,
                    );
                    ui.add_space(2.0 * s);
                    let btn_h = (23.5 * s).clamp(21.5, 27.0);
                    if island_pill_btn_role(
                        ui,
                        "mail_connecting_settings",
                        l_loc(loc, "去设置", "Settings"),
                        TypeRole::Footnote,
                        Weight::Medium,
                        btn_h,
                        12.0 * s,
                        dom.chip_bg,
                        dom.chip_hover,
                        skin.text_primary,
                        s,
                    )
                    .clicked()
                    {
                        out.commands
                            .push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                        *close_now = true;
                    }
                });
            return;
        }

        // 4. 已连接（或无快照单元测试回退）：顶部精简状态条 + 验证码卡片 + 最近收件箱邮件
        let inbox_total = mail_snap.as_ref().and_then(|snap| snap.inbox_total);
        let status_prefix = if email.is_empty() {
            l_loc(loc, "邮箱", "Mail")
        } else {
            email
        };
        let status_line = match inbox_total {
            Some(total) => {
                if loc.is_english() {
                    format!("{status_prefix} · {total} msgs")
                } else {
                    format!("{status_prefix} · 收件箱 {total} 封")
                }
            }
            None => format!("{status_prefix} · {}", l_loc(loc, "已连接", "Connected")),
        };
        let strip_h = 19.0 * s;
        split_row(
            ui,
            strip_h,
            |ui| {
                ui.spacing_mut().item_spacing.x = 5.0 * s;
                let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0 * s), Sense::hover());
                ui.painter().circle_filled(dr.center(), 3.0 * s, dom.accent);
                let g_st = fit_single_line_galley(
                    ui.painter(),
                    &status_line,
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_secondary,
                    ui.available_width(),
                );
                let (sr, _) = ui.allocate_exact_size(g_st.size(), Sense::hover());
                paint_crisp_galley(ui.painter(), sr.min, g_st, skin.text_secondary);
            },
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.0 * s;
                let btn_h = (18.0 * s).clamp(17.0, 21.0);
                if island_pill_btn_role(
                    ui,
                    "mail_strip_settings",
                    l_loc(loc, "设置", "Settings"),
                    TypeRole::Caption,
                    Weight::Medium,
                    btn_h,
                    7.5 * s,
                    dom.chip_bg,
                    dom.chip_hover,
                    skin.text_secondary,
                    s,
                )
                .clicked()
                {
                    out.commands
                        .push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                    *close_now = true;
                }
                if island_pill_btn_role(
                    ui,
                    "mail_strip_refresh",
                    l_loc(loc, "刷新", "Refresh"),
                    TypeRole::Caption,
                    Weight::Medium,
                    btn_h,
                    7.5 * s,
                    dom.chip_bg,
                    dom.chip_hover,
                    skin.text_primary,
                    s,
                )
                .clicked()
                {
                    out.commands.push(StageCommand::PollMailNow);
                }
            },
        );
        ui.add_space(4.0 * s);

        let recent_mails: &[MailPreviewItem] = mail_snap
            .as_ref()
            .map(|snap| snap.recent_mails.as_slice())
            .unwrap_or(&[]);

        if body.recent_otps.is_empty() && recent_mails.is_empty() {
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: (6.0 * s) as i8,
                    right: (6.0 * s) as i8,
                    top: (4.0 * s) as i8,
                    bottom: (4.0 * s) as i8,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0 * s;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * s;
                        let (ir, _) =
                            ui.allocate_exact_size(Vec2::splat(22.0 * s), Sense::hover());
                        paint_empty_illustration(
                            ui.painter(),
                            ir.center(),
                            22.0 * s,
                            EmptyIllustration::MailRadarCheck,
                            &skin,
                            0.0,
                        );
                        paint_mail_label(
                            ui,
                            l_loc(
                                loc,
                                "已连接 · 正在守望新验证码邮件",
                                "Connected · Watching for OTPs",
                            ),
                            TypeRole::Headline,
                            Weight::Bold,
                            skin.text_primary,
                            s,
                        );
                    });
                    paint_wrapped_mail_text(
                        ui,
                        l_loc(
                            loc,
                            "收到登录验证码后自动呈现，支持一键复制",
                            "Login codes appear here for one-click copy",
                        ),
                        TypeRole::Footnote,
                        Weight::Regular,
                        skin.text_muted,
                        2,
                    );
                    ui.add_space(1.0 * s);
                    let btn_h = (23.0 * s).clamp(21.0, 27.0);
                    if island_pill_btn_role(
                        ui,
                        "mail_poll_now_cta",
                        l_loc(loc, "立即查信", "Check Now"),
                        TypeRole::Footnote,
                        Weight::Medium,
                        btn_h,
                        12.0 * s,
                        dom.accent_pill_bg,
                        dom.accent_pill_hover,
                        dom.accent_pill_fg,
                        s,
                    )
                    .clicked()
                    {
                        out.commands.push(StageCommand::PollMailNow);
                    }
                });
            return;
        }

        let scroll_out = egui::ScrollArea::vertical()
            .id_salt("peeko_mail_inbox_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(88.0 * s)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.5 * s;

                for (index, otp) in body.recent_otps.iter().take(4).enumerate() {
                    let is_latest = index == 0;
                    let fill = if is_latest {
                        dom.card_bg
                    } else {
                        Color32::TRANSPARENT
                    };
                    egui::Frame::NONE
                        .fill(fill)
                        .stroke(Stroke::NONE)
                        .corner_radius(if is_latest { 11.0 * s } else { 8.0 * s })
                        .inner_margin(egui::Margin::symmetric(
                            (10.0 * s) as i8,
                            (if is_latest { 7.0 } else { 4.0 } * s) as i8,
                        ))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 2.5 * s;
                            let otp_key = format!("{}|{}", otp.received_hhmm, otp.code);
                            let default_disp = otp.display_code();
                            let is_masked = default_disp.contains('•');
                            let is_revealed = is_masked
                                && self.revealed_otp_key.as_deref() == Some(otp_key.as_str());
                            let shown_code = if is_revealed {
                                otp.code.as_str()
                            } else {
                                default_disp.as_str()
                            };

                            split_row(
                                ui,
                                if is_latest { 26.0 * s } else { 21.0 * s },
                                |ui| {
                                    let code_col = if otp.copied {
                                        skin.text_secondary
                                    } else {
                                        dom.accent
                                    };
                                    let code_font = if is_latest {
                                        tfont(Surface::Panel, TypeRole::Numeral, s)
                                    } else {
                                        tfont(Surface::Panel, TypeRole::Title2, s)
                                    };
                                    let g_code = fit_single_line_galley(
                                        ui.painter(),
                                        shown_code,
                                        code_font,
                                        code_col,
                                        ui.available_width(),
                                    );
                                    let (cr, _) =
                                        ui.allocate_exact_size(g_code.size(), Sense::hover());
                                    paint_crisp_galley(ui.painter(), cr.min, g_code, code_col);
                                },
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0 * s;
                                    let copy_lbl = if otp.copied {
                                        l_loc(loc, "已复制", "Copied")
                                    } else {
                                        l_loc(loc, "复制", "Copy")
                                    };
                                    let copy_h = if is_latest {
                                        (24.0 * s).clamp(22.0, 28.0)
                                    } else {
                                        20.0 * s
                                    };
                                    if island_pill_btn_role(
                                        ui,
                                        ("mail_otp_copy", index),
                                        copy_lbl,
                                        if is_latest {
                                            TypeRole::Footnote
                                        } else {
                                            TypeRole::Caption
                                        },
                                        Weight::Medium,
                                        copy_h,
                                        if is_latest { 11.0 * s } else { 8.5 * s },
                                        skin.neutral_chip,
                                        skin.neutral_chip_hover,
                                        skin.text_primary,
                                        s,
                                    )
                                    .clicked()
                                    {
                                        out.commands.push(StageCommand::CopyOtp(otp.code.clone()));
                                        *close_now = true;
                                    }

                                    if is_masked {
                                        let rev_lbl = if is_revealed {
                                            l_loc(loc, "隐藏", "Hide")
                                        } else {
                                            l_loc(loc, "显码", "Show")
                                        };
                                        let rev_bg = if is_revealed {
                                            dom.accent_pill_bg
                                        } else {
                                            dom.chip_bg
                                        };
                                        let rev_fg = if is_revealed {
                                            dom.accent_pill_fg
                                        } else {
                                            skin.text_secondary
                                        };
                                        if island_pill_btn_role(
                                            ui,
                                            ("mail_otp_reveal", index),
                                            rev_lbl,
                                            TypeRole::Caption,
                                            Weight::Medium,
                                            20.5 * s,
                                            8.0 * s,
                                            rev_bg,
                                            dom.chip_hover,
                                            rev_fg,
                                            s,
                                        )
                                        .clicked()
                                        {
                                            if is_revealed {
                                                self.revealed_otp_key = None;
                                            } else {
                                                self.revealed_otp_key = Some(otp_key);
                                            }
                                        }
                                    }
                                },
                            );

                            let raw_subj = otp.subject.trim();
                            let subj = if is_masked && !is_revealed {
                                replace_otp_code_with_mask(raw_subj, &otp.code)
                            } else {
                                raw_subj.to_owned()
                            };
                            let meta = if subj.is_empty() || subj == otp.sender.trim() {
                                format!("{} · {}", otp.sender, otp.received_hhmm)
                            } else {
                                format!("{} · {} · {}", otp.sender, subj, otp.received_hhmm)
                            };
                            let g_meta = fit_single_line_galley(
                                ui.painter(),
                                &meta,
                                tfont(Surface::Panel, TypeRole::Footnote, s),
                                skin.text_secondary,
                                ui.available_width(),
                            );
                            let (mr, _) = ui.allocate_exact_size(g_meta.size(), Sense::hover());
                            paint_crisp_galley(ui.painter(), mr.min, g_meta, skin.text_secondary);
                        });
                }

                if !recent_mails.is_empty() {
                    if !body.recent_otps.is_empty() {
                        ui.add_space(2.0 * s);
                        paint_mail_label(
                            ui,
                            l_loc(loc, "最近邮件", "Recent Mail"),
                            TypeRole::Caption,
                            Weight::Medium,
                            skin.text_muted,
                            s,
                        );
                    }
                    for (idx, item) in recent_mails.iter().take(10).enumerate() {
                        let rel = format_mail_relative_time(item.received_unix, body.now, loc);
                        let sender = if item.sender.trim().is_empty() {
                            l_loc(loc, "未知发件人", "Unknown sender")
                        } else {
                            item.sender.trim()
                        };
                        let raw_subject = if item.subject.trim().is_empty() {
                            l_loc(loc, "(无主题)", "(No subject)")
                        } else {
                            item.subject.trim()
                        };
                        let subject = mask_mail_subject_for_display(
                            raw_subject,
                            item.otp_code.as_deref(),
                            item.received_unix,
                            body.recent_otps,
                            body.now.timestamp(),
                        );

                        egui::Frame::NONE
                            .fill(dom.card_bg)
                            .stroke(Stroke::NONE)
                            .corner_radius(8.5 * s)
                            .inner_margin(egui::Margin::symmetric(
                                (9.0 * s) as i8,
                                (5.0 * s) as i8,
                            ))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 2.0 * s;
                                split_row(
                                    ui,
                                    17.5 * s,
                                    |ui| {
                                        let g_sender = fit_single_line_galley(
                                            ui.painter(),
                                            sender,
                                            tfont_w(
                                                Surface::Panel,
                                                TypeRole::Footnote,
                                                Weight::Medium,
                                                s,
                                            ),
                                            skin.text_primary,
                                            ui.available_width(),
                                        );
                                        let (sr, _) =
                                            ui.allocate_exact_size(g_sender.size(), Sense::hover());
                                        paint_crisp_galley(
                                            ui.painter(),
                                            sr.min,
                                            g_sender,
                                            skin.text_primary,
                                        );
                                    },
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0 * s;
                                        if let Some(code) = item.otp_code.as_deref() {
                                            if island_pill_btn_role(
                                                ui,
                                                ("mail_row_otp", item.uid, idx),
                                                l_loc(loc, "复制验证码", "Copy Code"),
                                                TypeRole::Caption,
                                                Weight::Medium,
                                                17.5 * s,
                                                7.5 * s,
                                                dom.accent_pill_bg,
                                                dom.accent_pill_hover,
                                                dom.accent_pill_fg,
                                                s,
                                            )
                                            .clicked()
                                            {
                                                out.commands
                                                    .push(StageCommand::CopyOtp(code.to_owned()));
                                                *close_now = true;
                                            }
                                        }
                                        if !rel.is_empty() {
                                            let g_rel = ui.painter().layout_no_wrap(
                                                rel,
                                                tfont_w(
                                                    Surface::Panel,
                                                    TypeRole::Caption,
                                                    Weight::Regular,
                                                    s,
                                                ),
                                                skin.text_muted,
                                            );
                                            let (tr, _) = ui.allocate_exact_size(
                                                g_rel.size(),
                                                Sense::hover(),
                                            );
                                            paint_crisp_galley(
                                                ui.painter(),
                                                tr.min,
                                                g_rel,
                                                skin.text_muted,
                                            );
                                        }
                                    },
                                );
                                let g_subj = fit_single_line_galley(
                                    ui.painter(),
                                    &subject,
                                    tfont(Surface::Panel, TypeRole::Footnote, s),
                                    skin.text_secondary,
                                    ui.available_width(),
                                );
                                let (mr, _) =
                                    ui.allocate_exact_size(g_subj.size(), Sense::hover());
                                paint_crisp_galley(
                                    ui.painter(),
                                    mr.min,
                                    g_subj,
                                    skin.text_secondary,
                                );
                            });
                    }
                }
                ui.add_space(2.0 * s);
            });

        if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
            && ui.rect_contains_pointer(scroll_out.inner_rect)
        {
            super::mark_panel_wheel_owned(ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::mail_otp::MailStatusSnapshot;
    use chrono::TimeZone;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                out.push((t.galley.text().to_owned(), t.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn mail_subject_masking_matches_fresh_copied_aged_and_fallback_states() {
        let now_ts = 1_796_000_000i64;
        let code = "849201";
        let masked = mask_otp_code(code);
        assert_eq!(masked, "84••••");
        let subject = "登录验证码 849201（重复确认 849201）";

        // 1. 刚收到（未复制且 < 60s）：保持与主卡片一致可见
        let fresh_otp = OtpDelivery {
            code: code.into(),
            sender: "DemoAuth".into(),
            subject: subject.into(),
            received_hhmm: "14:30".into(),
            arrived_at: Instant::now(),
            copied: false,
        };
        assert_eq!(
            mask_mail_subject_for_display(subject, Some(code), now_ts - 5, &[fresh_otp], now_ts),
            subject
        );

        // 2. 已复制（即使刚收到）：主题中所有明文验证码全部打码
        let copied_otp = OtpDelivery {
            code: code.into(),
            sender: "DemoAuth".into(),
            subject: subject.into(),
            received_hhmm: "14:30".into(),
            arrived_at: Instant::now(),
            copied: true,
        };
        assert_eq!(
            mask_mail_subject_for_display(subject, Some(code), now_ts - 5, &[copied_otp], now_ts),
            "登录验证码 84••••（重复确认 84••••）"
        );

        // 3. 到达超过 60s（未复制）：主题中所有明文验证码全部打码
        let aged_otp = OtpDelivery {
            code: code.into(),
            sender: "DemoAuth".into(),
            subject: subject.into(),
            received_hhmm: "14:28".into(),
            arrived_at: Instant::now() - Duration::from_secs(90),
            copied: false,
        };
        assert_eq!(
            mask_mail_subject_for_display(subject, Some(code), now_ts - 90, &[aged_otp], now_ts),
            "登录验证码 84••••（重复确认 84••••）"
        );

        // 4. recent_otps 无对应记录时按收信时间 >= 60s 兜底打码
        assert_eq!(
            mask_mail_subject_for_display(subject, Some(code), now_ts - 20, &[], now_ts),
            subject
        );
        assert_eq!(
            mask_mail_subject_for_display(subject, Some(code), now_ts - 60, &[], now_ts),
            "登录验证码 84••••（重复确认 84••••）"
        );
        assert_eq!(
            mask_mail_subject_for_display(subject, Some(code), 0, &[], now_ts),
            "登录验证码 84••••（重复确认 84••••）"
        );

        // 5. 普通无验证码邮件主题不受影响
        assert_eq!(
            mask_mail_subject_for_display("普通账单通知 849201", None, now_ts - 120, &[], now_ts),
            "普通账单通知 849201"
        );
    }

    #[test]
    fn mail_tab_masks_otp_consistently_across_card_subject_and_list_button() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 30, 14, 30, 0)
            .single()
            .unwrap();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut settings = Settings::default();
        settings.mail_otp.enabled = true;
        settings.mail_otp.email = "demo@example.com".into();
        let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(396.0, 140.0));

        let code = "849201";
        let masked_code = mask_otp_code(code);
        let raw_subject = "登录验证码 849201 有效";

        let cases = [
            ("fresh", false, Duration::from_secs(0), now.timestamp() - 5, false),
            ("copied", true, Duration::from_secs(0), now.timestamp() - 5, true),
            ("aged", false, Duration::from_secs(90), now.timestamp() - 90, true),
        ];

        for (case_name, copied, elapsed, received_unix, expect_masked) in cases {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let mut panel = PawPanelState::default();
            let mut daily = DailyState::default();

            let otp = OtpDelivery {
                code: code.into(),
                sender: "DemoAuth".into(),
                subject: raw_subject.into(),
                received_hhmm: "14:30".into(),
                arrived_at: Instant::now() - elapsed,
                copied,
            };
            let otps = [otp.clone()];
            let mail_snap = MailStatusSnapshot {
                phase: MailConnectionPhase::Connected,
                badge_text: "已连接".into(),
                detail_text: String::new(),
                status_text: String::new(),
                test_result: None,
                saved_credential_key: None,
                recent_otps: vec![otp],
                recent_mails: vec![MailPreviewItem {
                    uid: 101,
                    sender: "DemoAuth".into(),
                    subject: raw_subject.into(),
                    received_unix,
                    otp_code: Some(code.into()),
                }],
                inbox_total: Some(12),
            };

            let mut run_frame = |events: Vec<egui::Event>, time: f64| -> (Vec<(String, Rect)>, PawFrameOutput, bool) {
                let mut frame_out = PawFrameOutput::default();
                let mut close_now = false;
                let full = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        time: Some(time),
                        ..Default::default()
                    },
                    |ctx| {
                        set_active_drawer_scale(ctx, 1.0);
                        set_desktop_skin(
                            ctx,
                            resolve_effective_desktop_skin(ctx, &settings, 14 * 60, false),
                        );
                        set_active_mail_status(ctx, &mail_snap);
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip_svc,
                                    recent_otps: &otps,
                                    media: None,
                                    lyrics: None,
                                    calendar: None,
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                panel.render_tab_mail(ui, &body, &mut close_now, &mut frame_out);
                            });
                    },
                );
                let mut texts = Vec::new();
                for cs in &full.shapes {
                    collect_texts(&cs.shape, &mut texts);
                }
                (texts, frame_out, close_now)
            };

            // 1. 顶部视图：核对主验证码大卡与元信息主题打码状态
            let _ = run_frame(Vec::new(), 0.0);
            let (top_texts, _, _) = run_frame(Vec::new(), 0.05);
            assert!(
                !top_texts.iter().any(|(t, _)| t.contains("复制 849201")),
                "[{case_name}] list button must never embed raw OTP digits: {top_texts:?}"
            );
            if expect_masked {
                assert!(
                    top_texts.iter().any(|(t, _)| t == masked_code.as_str()),
                    "[{case_name}] main card must render masked OTP {masked_code}: {top_texts:?}"
                );
                assert!(
                    top_texts.iter().any(|(t, _)| t.contains("登录验证码 84•••• 有效")),
                    "[{case_name}] subject line must mask OTP digits: {top_texts:?}"
                );
                assert!(
                    !top_texts.iter().any(|(t, _)| t.contains(code)),
                    "[{case_name}] masked state must not leak raw OTP anywhere: {top_texts:?}"
                );
            } else {
                assert!(
                    top_texts.iter().any(|(t, _)| t == code),
                    "[{case_name}] fresh main card must show OTP code: {top_texts:?}"
                );
                assert!(
                    top_texts.iter().any(|(t, _)| t.contains(raw_subject)),
                    "[{case_name}] fresh subject should match main card visibility: {top_texts:?}"
                );
            }

            // 2. 滚动至最近邮件行：核对固定「复制验证码」按钮、主题一致性及点击仍复制原码
            for step in 0..8 {
                let _ = run_frame(
                    vec![
                        egui::Event::PointerMoved(Pos2::new(198.0, 60.0)),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: Vec2::new(0.0, -120.0),
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    0.10 + step as f64 * 0.05,
                );
            }
            let (scrolled_texts, _, _) = run_frame(Vec::new(), 0.55);
            assert!(
                !scrolled_texts.iter().any(|(t, _)| t.contains("复制 849201")),
                "[{case_name}] scrolled list must never show raw OTP in copy button: {scrolled_texts:?}"
            );
            if expect_masked {
                assert!(
                    scrolled_texts.iter().any(|(t, _)| t == "登录验证码 84•••• 有效"),
                    "[{case_name}] recent mail row subject must be masked: {scrolled_texts:?}"
                );
                assert!(
                    !scrolled_texts.iter().any(|(t, _)| t.contains(code)),
                    "[{case_name}] scrolled masked view must not leak raw OTP: {scrolled_texts:?}"
                );
            } else {
                assert!(
                    scrolled_texts.iter().any(|(t, _)| t == raw_subject),
                    "[{case_name}] fresh recent mail row subject should remain visible: {scrolled_texts:?}"
                );
            }
            let (_, btn_rect) = scrolled_texts
                .iter()
                .find(|(t, _)| t == "复制验证码")
                .unwrap_or_else(|| {
                    panic!(
                        "[{case_name}] recent mail row must render fixed 复制验证码 button: {scrolled_texts:?}"
                    )
                });
            let click_pt = btn_rect.center();
            let _ = run_frame(
                vec![
                    egui::Event::PointerMoved(click_pt),
                    egui::Event::PointerButton {
                        pos: click_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                0.60,
            );
            let (_, click_out, click_close) = run_frame(
                vec![
                    egui::Event::PointerMoved(click_pt),
                    egui::Event::PointerButton {
                        pos: click_pt,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                0.65,
            );
            assert!(click_close, "[{case_name}] clicking 复制验证码 should close panel");
            assert!(
                click_out
                    .commands
                    .iter()
                    .any(|c| matches!(c, StageCommand::CopyOtp(copied_val) if copied_val == code)),
                "[{case_name}] clicking 复制验证码 must dispatch raw CopyOtp({code}): {:?}",
                click_out.commands
            );
        }
    }
}
