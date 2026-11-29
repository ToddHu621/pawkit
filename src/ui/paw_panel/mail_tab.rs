//! 邮箱验证码分页：真实连接态反馈、未配置引导、防窥验证码大卡与最近收件箱列表。

use super::tab_helpers::{
    fit_single_line_galley, island_pill_btn_role, paint_empty_illustration, EmptyIllustration,
};
use super::*;
use crate::assist::mail_otp::{MailConnectionPhase, MailPreviewItem};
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

fn format_mail_relative_time(received_unix: i64, now: DateTime<Local>) -> String {
    if received_unix <= 0 {
        return String::new();
    }
    let diff = now.timestamp() - received_unix;
    if diff < 60 {
        "刚刚".into()
    } else if diff < 3600 {
        format!("{}分钟前", diff / 60)
    } else if diff < 86_400 {
        format!("{}小时前", diff / 3600)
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
                "开启后自动守望验证码与最新邮件"
            } else if email.is_empty() {
                "还没填好收信邮箱"
            } else {
                "邮箱尚未完成授权配置"
            };
            let detail = if !enabled {
                "在设置填好邮箱与客户端授权码，收到的验证码自动提取并 60 秒打码"
            } else if email.is_empty() {
                "开启后自动守望验证码与最新邮件，请先填写邮箱地址和授权码"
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
                        "绑定邮箱",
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
            let heading = snap
                .map(|st| st.badge_text.trim())
                .filter(|t| !t.is_empty())
                .unwrap_or("邮箱连接异常");
            let err_detail = snap
                .map(|st| st.resolved_detail().trim())
                .filter(|t| !t.is_empty())
                .unwrap_or("连接邮箱失败，请检查网络连接或客户端授权码设置。");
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
                            "重试",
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
                            "检查设置",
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
            let detail = mail_snap
                .as_ref()
                .map(|snap| snap.resolved_detail().trim())
                .filter(|t| !t.is_empty())
                .unwrap_or("正在通过加密通道连接收件箱并同步最新邮件");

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
                            "正在连接邮箱…",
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
                        "去设置",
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
        let status_prefix = if email.is_empty() { "邮箱" } else { email };
        let status_line = match inbox_total {
            Some(total) => format!("{status_prefix} · 收件箱 {total} 封"),
            None => format!("{status_prefix} · 已连接"),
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
                    "设置",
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
                    "刷新",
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
                            "已连接 · 正在守望新验证码邮件",
                            TypeRole::Headline,
                            Weight::Bold,
                            skin.text_primary,
                            s,
                        );
                    });
                    paint_wrapped_mail_text(
                        ui,
                        "收到登录验证码后自动呈现，支持一键复制",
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
                        "立即查信",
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
                                    let copy_lbl = if otp.copied { "已复制" } else { "复制" };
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
                                        let rev_lbl = if is_revealed { "隐藏" } else { "显码" };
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

                            let subj = otp.subject.trim();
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
                            "最近邮件",
                            TypeRole::Caption,
                            Weight::Medium,
                            skin.text_muted,
                            s,
                        );
                    }
                    for (idx, item) in recent_mails.iter().take(10).enumerate() {
                        let rel = format_mail_relative_time(item.received_unix, body.now);
                        let sender = if item.sender.trim().is_empty() {
                            "未知发件人"
                        } else {
                            item.sender.trim()
                        };
                        let subject = if item.subject.trim().is_empty() {
                            "(无主题)"
                        } else {
                            item.subject.trim()
                        };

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
                                            let pill_lbl = format!("复制 {code}");
                                            if island_pill_btn_role(
                                                ui,
                                                ("mail_row_otp", item.uid, idx),
                                                &pill_lbl,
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
                                    subject,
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
