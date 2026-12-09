use super::controls::{
    drawer_check_circle, drawer_header, drawer_micro_btn, split_row_right_first,
};
use super::super::StageCommand;
use crate::assist::mail_otp::{MailConnectionPhase, MailStatusSnapshot};
use crate::assist::safe_clipboard::{
    classify_clip_text, clip_line_count, copy_from_history, preview_single_line, ClipKind,
    SafeClipboardService,
};
use crate::assist::{drag_file_out, open_file_or_reveal};
use crate::config::{DailyState, Settings, TodoEdit};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{
    active_desktop_skin, active_drawer_scale, chip_button, ensure_contrast_over,
    paint_liquid_hairline, pill_action_button, tfont, tfont_w, DesktopSkinPalette, PawCushionStyle,
    Surface, TypeRole, Weight,
};
use chrono::{DateTime, Local, Timelike};
use eframe::egui::{self, Color32, CursorIcon, Id, Sense, Stroke, Vec2};

#[allow(clippy::too_many_arguments)]
pub(super) fn render_yarn_drawer(
    ui: &mut egui::Ui,
    now: DateTime<Local>,
    settings: &Settings,
    daily: &mut DailyState,
    clip_svc: &SafeClipboardService,
    mail_snap: &MailStatusSnapshot,
    yarn_subtab: &mut u8,
    todo_draft: &mut String,
    todo_repeat_daily: &mut bool,
    clip_search: &mut String,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) -> bool {
    let loc = active_locale(ui.ctx());
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let (settings_section, settings_label) = match *yarn_subtab {
        1 => (
            SettingsSection::Clipboard,
            l_loc(loc, "剪贴板设置", "Clipboard Settings"),
        ),
        2 => (
            SettingsSection::Mail,
            l_loc(loc, "验证码设置", "Mail OTP Settings"),
        ),
        _ => (
            SettingsSection::Shelf,
            l_loc(loc, "置物架设置", "Shelf Settings"),
        ),
    };
    let paw_style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    drawer_header(
        ui,
        l_loc(loc, "收纳 · 暂存 · 剪贴板 · 验证码", "Shelf · Clipboard · OTP"),
        &paw_style,
        false,
        settings.paw_reduce_motion,
        StageCommand::OpenSettingsSection(settings_section),
        Some(settings_label),
        true,
        commands,
        close_drawer,
    );

    // 顶部三合一轻巧分页胶囊
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0 * s, 4.0 * s);
        let clip_cnt = clip_svc.lock().items.len();
        let tabs = [
            (
                0u8,
                format!(
                    "{} ({})",
                    l_loc(loc, "文件与待办", "Files & Todo"),
                    daily.shelf_files.len()
                ),
            ),
            (
                1u8,
                format!("{} ({clip_cnt})", l_loc(loc, "安全剪贴板", "Clipboard")),
            ),
            (
                2u8,
                format!(
                    "{} ({})",
                    l_loc(loc, "验证码", "OTP"),
                    mail_snap.recent_otps.len()
                ),
            ),
        ];
        for (idx, lbl) in tabs {
            if chip_button(ui, &lbl, *yarn_subtab == idx).clicked() {
                *yarn_subtab = idx;
            }
        }
    });
    ui.add_space(6.0 * s);

    if *yarn_subtab == 1 {
        return render_yarn_clipboard_tab(
            ui,
            settings,
            clip_svc,
            clip_search,
            &skin,
            s,
            commands,
            close_drawer,
        );
    }

    if *yarn_subtab == 2 {
        render_yarn_mail_otp_tab(
            ui,
            now,
            settings,
            mail_snap,
            &skin,
            s,
            commands,
            close_drawer,
        );
        return false;
    }

    render_yarn_shelf_section(ui, daily, &skin, s, commands, close_drawer);

    let hr_y = ui
        .allocate_exact_size(Vec2::new(ui.available_width(), 9.0 * s), Sense::hover())
        .0
        .center()
        .y;
    paint_liquid_hairline(
        ui.painter(),
        ui.min_rect().left(),
        ui.min_rect().right(),
        hr_y,
        &skin,
        s,
    );

    render_yarn_daily_todo_section(
        ui,
        now,
        settings,
        daily,
        todo_draft,
        todo_repeat_daily,
        &skin,
        s,
        commands,
        close_drawer,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_yarn_clipboard_tab(
    ui: &mut egui::Ui,
    settings: &Settings,
    clip_svc: &SafeClipboardService,
    clip_search: &mut String,
    skin: &DesktopSkinPalette,
    s: f32,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) -> bool {
    let loc = active_locale(ui.ctx());
    let mut editing = false;
    let mut h = clip_svc.lock();
    let f_note = tfont(Surface::Stage, TypeRole::Callout, s);
    if !settings.safe_clipboard_enabled {
        ui.label(
            egui::RichText::new(l_loc(
                loc,
                "安全剪贴板记录已关闭，可在「助手设置」中开启。",
                "Safe Clipboard is off. Enable it in Settings.",
            ))
            .font(f_note)
            .color(skin.text_secondary),
        );
    } else if h.items.is_empty() {
        egui::Frame::NONE
            .fill(skin.stage_card)
            .corner_radius(8.0 * s)
            .inner_margin(egui::Margin::symmetric(
                (10.0 * s).round() as i8,
                (8.0 * s).round() as i8,
            ))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(l_loc(
                        loc,
                        "复制文字或图片后会自动收纳在这里（自动过滤 1Password / Bitwarden 等密码管理器敏感项）~",
                        "Copied text & images appear here (password managers auto-skipped).",
                    ))
                    .font(f_note)
                    .color(skin.text_secondary),
                );
            });
    } else {
        let has_clip_query = !clip_search.is_empty();
        let mut clear_clip_query = false;
        split_row_right_first(
            ui,
            25.0 * s,
            |ui| {
                let sw = ui.available_width().max(80.0 * s);
                let search_resp = ui.add_sized(
                    [sw, 24.0 * s],
                    egui::TextEdit::singleline(clip_search)
                        .hint_text(l_loc(loc, "搜索剪贴板关键词…", "Search clipboard…")),
                );
                editing |= search_resp.has_focus()
                    || ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
            },
            |ui| {
                if drawer_micro_btn(
                    ui,
                    l_loc(loc, "清空未置顶", "Clear Unpinned"),
                    false,
                    skin,
                    s,
                )
                .clicked()
                {
                    h.clear_recent();
                }
                if has_clip_query
                    && drawer_micro_btn(ui, l_loc(loc, "清除", "Clear"), false, skin, s).clicked()
                {
                    clear_clip_query = true;
                }
            },
        );
        if clear_clip_query {
            clip_search.clear();
        }
        ui.add_space(4.0 * s);
        let q = clip_search.trim().to_lowercase();
        let mut pin_idx = None;
        let mut rm_idx = None;
        let mut copy_txt = None;
        let mut paste_txt = None;
        let f_clip = tfont(Surface::Stage, TypeRole::Body, s);
        egui::ScrollArea::vertical()
            .id_salt("yarn_clip_scroll")
            .max_height(182.0 * s)
            .show(ui, |ui| {
                for (i, entry) in h.items.iter().enumerate() {
                    if !q.is_empty() && !entry.text.to_lowercase().contains(&q) {
                        continue;
                    }
                    let hover_id = Id::new(("yarn_clip_row_hov", i));
                    let row_hovered = ui
                        .ctx()
                        .data(|d| d.get_temp::<bool>(hover_id))
                        .unwrap_or(false);
                    let kind = classify_clip_text(&entry.text);
                    let lines = clip_line_count(&entry.text);
                    let preview = entry.image.map_or_else(
                        || preview_single_line(&entry.text, 24),
                        |image| {
                            format!(
                                "{} {}×{}",
                                l_loc(loc, "图片", "Image"),
                                image.width,
                                image.height
                            )
                        },
                    );
                    let row_scope = ui.scope(|ui| {
                        egui::Frame::NONE
                            .fill(if row_hovered {
                                skin.hover_fill
                            } else {
                                Color32::TRANSPARENT
                            })
                            .corner_radius(egui::CornerRadius::same((6.0 * s).round() as u8))
                            .inner_margin(egui::Margin::symmetric(
                                (4.0 * s).round() as i8,
                                (2.0 * s).round() as i8,
                            ))
                            .show(ui, |ui| {
                                split_row_right_first(
                                    ui,
                                    22.0 * s,
                                    |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0 * s;
                                            let tag = if entry.pinned {
                                                "★"
                                            } else {
                                                match kind {
                                                    ClipKind::Color(_, _, _) => {
                                                        l_loc(loc, "色", "C")
                                                    }
                                                    ClipKind::Url { .. } => {
                                                        l_loc(loc, "链", "L")
                                                    }
                                                    ClipKind::Code => l_loc(loc, "码", "</>"),
                                                    ClipKind::Text => "·",
                                                }
                                            };
                                            if let ClipKind::Color(r, g, b) = kind {
                                                let sw_r = ui
                                                    .allocate_exact_size(
                                                        Vec2::splat(10.0 * s),
                                                        Sense::hover(),
                                                    )
                                                    .0;
                                                ui.painter().rect_filled(
                                                    sw_r,
                                                    2.5 * s,
                                                    Color32::from_rgb(r, g, b),
                                                );
                                            } else {
                                                ui.label(
                                                    egui::RichText::new(tag)
                                                        .font(tfont(
                                                            Surface::Stage,
                                                            TypeRole::Caption,
                                                            s,
                                                        ))
                                                        .color(if entry.pinned {
                                                            skin.caramel
                                                        } else {
                                                            skin.sapphire
                                                        }),
                                                );
                                            }
                                            let label_txt = if lines > 1 {
                                                if loc.is_english() {
                                                    format!("{preview} +{lines}L")
                                                } else {
                                                    format!("{preview} +{lines}行")
                                                }
                                            } else {
                                                preview.clone()
                                            };
                                            let resp = ui
                                                .add(
                                                    egui::Label::new(
                                                        egui::RichText::new(label_txt)
                                                            .font(f_clip.clone())
                                                            .color(if entry.pinned {
                                                                skin.caramel
                                                            } else {
                                                                skin.text_primary
                                                            }),
                                                    )
                                                    .truncate()
                                                    .sense(Sense::click()),
                                                )
                                                .on_hover_cursor(CursorIcon::PointingHand);
                                            if resp.clicked() {
                                                copy_txt = Some(entry.clone());
                                            }
                                        });
                                    },
                                    |ui| {
                                        if row_hovered {
                                            if drawer_micro_btn(
                                                ui,
                                                l_loc(loc, "贴回", "Paste"),
                                                false,
                                                skin,
                                                s,
                                            )
                                            .clicked()
                                            {
                                                paste_txt = Some(entry.clone());
                                            }
                                            if drawer_micro_btn(
                                                ui,
                                                if entry.pinned {
                                                    l_loc(loc, "取消", "Unpin")
                                                } else {
                                                    l_loc(loc, "置顶", "Pin")
                                                },
                                                false,
                                                skin,
                                                s,
                                            )
                                            .clicked()
                                            {
                                                pin_idx = Some(i);
                                            }
                                            if drawer_micro_btn(ui, "×", true, skin, s)
                                                .clicked()
                                            {
                                                rm_idx = Some(i);
                                            }
                                        } else {
                                            ui.label(
                                                egui::RichText::new(&entry.at)
                                                    .font(tfont(
                                                        Surface::Stage,
                                                        TypeRole::Footnote,
                                                        s,
                                                    ))
                                                    .color(skin.text_secondary),
                                            );
                                        }
                                    },
                                );
                            });
                    });
                    let next_hov = ui.rect_contains_pointer(row_scope.response.rect);
                    ui.ctx().data_mut(|d| d.insert_temp(hover_id, next_hov));
                }
            });
        let paste = paste_txt.is_some();
        if let Some(entry) = paste_txt.or(copy_txt) {
            if let Some(image) = entry.image {
                commands.push(StageCommand::RestoreClipboardImage { image, paste });
            } else if paste {
                commands.push(StageCommand::PasteBackClipboard(entry.text));
            } else if copy_from_history(&entry.text) {
                commands.push(StageCommand::NotifyCopied(l_loc(
                    loc,
                    "已复制剪贴板内容",
                    "Copied to clipboard",
                )));
            } else {
                commands.push(StageCommand::NotifyCopied(l_loc(
                    loc,
                    "复制失败，请重试",
                    "Copy failed, try again",
                )));
            }
            *close_drawer = true;
        }
        if let Some(i) = pin_idx {
            h.toggle_pin(i);
        }
        if let Some(i) = rm_idx {
            h.remove(i);
        }
    }
    editing
}

#[allow(clippy::too_many_arguments)]
fn render_yarn_mail_otp_tab(
    ui: &mut egui::Ui,
    now: DateTime<Local>,
    settings: &Settings,
    mail_snap: &MailStatusSnapshot,
    skin: &DesktopSkinPalette,
    s: f32,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) {
    let loc = active_locale(ui.ctx());
    let f_otp_note = tfont(Surface::Stage, TypeRole::Callout, s);
    let f_title = tfont(Surface::Stage, TypeRole::Headline, s);
    let f_code = tfont(Surface::Stage, TypeRole::Title2, s);
    let f_meta = tfont(Surface::Stage, TypeRole::Footnote, s);
    let f_sender = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
    let on_caramel = ensure_contrast_over(skin.on_accent, skin.caramel, 4.5);
    let email = settings.mail_otp.email.trim();
    let format_rel = |received_unix: i64| -> String {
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
    };

    if !settings.mail_otp.enabled
        || email.is_empty()
        || matches!(
            mail_snap.phase,
            MailConnectionPhase::Disabled | MailConnectionPhase::NeedsConfig
        )
    {
        let note = if !settings.mail_otp.enabled {
            l_loc(
                loc,
                "开启邮箱验证码守护后，收到登录/校验邮件时进宝会自动叼来验证码，复制或满 60 秒后自动打码防窥~",
                "Enable Mail OTP to auto-extract login codes and mask them after copy or 60s.",
            )
        } else if email.is_empty() {
            l_loc(
                loc,
                "还没填好收信邮箱，请先在设置中填写邮箱地址和客户端授权码~",
                "Set your email address and app password in Settings first.",
            )
        } else if loc.is_english() {
            let detail = mail_snap.resolved_detail().trim();
            if !detail.is_empty() && detail.is_ascii() {
                detail
            } else {
                "Finish email auth & test connection in Settings."
            }
        } else {
            let detail = mail_snap.resolved_detail().trim();
            if !detail.is_empty() && detail != "未启用邮箱验证码监听" {
                detail
            } else {
                "邮箱尚未完成授权配置，请先前往设置完成测试连接~"
            }
        };
        egui::Frame::NONE
            .fill(skin.stage_card)
            .corner_radius(8.0 * s)
            .inner_margin(egui::Margin::symmetric(
                (10.0 * s).round() as i8,
                (8.0 * s).round() as i8,
            ))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(note)
                            .font(f_otp_note)
                            .color(skin.text_secondary),
                    )
                    .wrap(),
                );
                ui.add_space(6.0 * s);
                if pill_action_button(
                    ui,
                    l_loc(loc, "去设置邮箱…", "Mail Settings…"),
                    skin.caramel,
                    on_caramel,
                )
                .clicked()
                {
                    commands.push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                    *close_drawer = true;
                }
            });
    } else if mail_snap.phase == MailConnectionPhase::Error {
        let err_col = ensure_contrast_over(skin.coral, skin.stage_card, 4.5);
        let heading = if loc.is_english() {
            let b = mail_snap.badge_text.trim();
            if !b.is_empty() && b.is_ascii() {
                b
            } else {
                "Mail Connection Error"
            }
        } else if mail_snap.badge_text.trim().is_empty() {
            "邮箱连接异常"
        } else {
            mail_snap.badge_text.trim()
        };
        let detail = mail_snap.resolved_detail().trim();
        let detail = if loc.is_english() {
            if !detail.is_empty() && detail.is_ascii() {
                detail
            } else {
                "Failed to connect. Check network or app password."
            }
        } else if detail.is_empty() {
            "连接邮箱失败，请检查网络连接或客户端授权码设置。"
        } else {
            detail
        };
        egui::Frame::NONE
            .fill(skin.stage_card)
            .stroke(Stroke::new(0.85 * s, err_col.gamma_multiply(0.45)))
            .corner_radius(8.0 * s)
            .inner_margin(egui::Margin::symmetric(
                (10.0 * s).round() as i8,
                (8.0 * s).round() as i8,
            ))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(heading).font(f_title).color(err_col));
                ui.add_space(3.0 * s);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(detail)
                            .font(f_otp_note)
                            .color(skin.text_secondary),
                    )
                    .wrap(),
                );
                ui.add_space(6.0 * s);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0 * s;
                    if pill_action_button(
                        ui,
                        l_loc(loc, "立即查信", "Check Now"),
                        skin.caramel,
                        on_caramel,
                    )
                    .clicked()
                    {
                        commands.push(StageCommand::PollMailNow);
                    }
                    if chip_button(ui, l_loc(loc, "检查设置", "Settings"), false).clicked() {
                        commands.push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                        *close_drawer = true;
                    }
                });
            });
    } else if mail_snap.phase == MailConnectionPhase::Testing {
        let detail = mail_snap.resolved_detail().trim();
        egui::Frame::NONE
            .fill(skin.stage_card)
            .corner_radius(8.0 * s)
            .inner_margin(egui::Margin::symmetric(
                (10.0 * s).round() as i8,
                (8.0 * s).round() as i8,
            ))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new(l_loc(loc, "正在连接邮箱…", "Connecting…"))
                        .font(f_title)
                        .color(skin.caramel),
                );
                let shown_detail = if loc.is_english() && !detail.is_ascii() {
                    "Connecting securely to sync your inbox."
                } else {
                    detail
                };
                if !shown_detail.is_empty() {
                    ui.add_space(3.0 * s);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(shown_detail)
                                .font(f_otp_note)
                                .color(skin.text_secondary),
                        )
                        .wrap(),
                    );
                }
                ui.add_space(6.0 * s);
                if chip_button(ui, l_loc(loc, "去设置", "Settings"), false).clicked() {
                    commands.push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                    *close_drawer = true;
                }
            });
    } else {
        let status_txt = match mail_snap.inbox_total {
            Some(total) => {
                if loc.is_english() {
                    format!("{email} · {total} msgs")
                } else {
                    format!("{email} · 收件箱 {total} 封")
                }
            }
            None => format!("{email} · {}", l_loc(loc, "已连接", "Connected")),
        };
        split_row_right_first(
            ui,
            22.0 * s,
            |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(status_txt)
                            .font(f_meta.clone())
                            .color(skin.text_secondary),
                    )
                    .truncate(),
                );
            },
            |ui| {
                if chip_button(ui, l_loc(loc, "立即查信", "Check Now"), false).clicked() {
                    commands.push(StageCommand::PollMailNow);
                }
            },
        );
        ui.add_space(4.0 * s);

        if mail_snap.recent_otps.is_empty() && mail_snap.recent_mails.is_empty() {
            egui::Frame::NONE
                .fill(skin.stage_card)
                .corner_radius(8.0 * s)
                .inner_margin(egui::Margin::symmetric(
                    (10.0 * s).round() as i8,
                    (8.0 * s).round() as i8,
                ))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(l_loc(
                                loc,
                                "已连接 · 正在后台只读守望新验证码邮件，点右上角「立即查信」可马上同步~",
                                "Connected · Watching for OTPs. Click Check Now to sync.",
                            ))
                            .font(f_otp_note)
                            .color(skin.text_secondary),
                        )
                        .wrap(),
                    );
                });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("yarn_otp_scroll")
                .max_height(190.0 * s)
                .show(ui, |ui| {
                    for otp in &mail_snap.recent_otps {
                        egui::Frame::NONE
                            .fill(skin.stage_card)
                            .corner_radius(8.0 * s)
                            .inner_margin(egui::Margin::symmetric(
                                (10.0 * s).round() as i8,
                                (6.0 * s).round() as i8,
                            ))
                            .show(ui, |ui| {
                                split_row_right_first(
                                    ui,
                                    26.0 * s,
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(otp.display_code())
                                                .font(f_code.clone())
                                                .color(skin.caramel),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(format!(
                                                    "{} · {}",
                                                    otp.sender, otp.received_hhmm
                                                ))
                                                .font(f_meta.clone())
                                                .color(skin.text_secondary),
                                            )
                                            .truncate(),
                                        );
                                    },
                                    |ui| {
                                        if chip_button(
                                            ui,
                                            l_loc(loc, "复制", "Copy"),
                                            !otp.copied,
                                        )
                                        .clicked()
                                        {
                                            commands
                                                .push(StageCommand::CopyOtp(otp.code.clone()));
                                            *close_drawer = true;
                                        }
                                    },
                                );
                            });
                        ui.add_space(4.0 * s);
                    }

                    if !mail_snap.recent_mails.is_empty() {
                        if !mail_snap.recent_otps.is_empty() {
                            ui.label(
                                egui::RichText::new(l_loc(loc, "最近邮件", "Recent Mail"))
                                    .font(f_meta.clone())
                                    .color(skin.text_muted),
                            );
                            ui.add_space(2.0 * s);
                        }
                        for item in mail_snap.recent_mails.iter().take(10) {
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
                            let subject =
                                crate::ui::paw_panel::mail_tab::mask_mail_subject_for_display(
                                    raw_subject,
                                    item.otp_code.as_deref(),
                                    item.received_unix,
                                    &mail_snap.recent_otps,
                                    now.timestamp(),
                                );
                            let rel = format_rel(item.received_unix);
                            egui::Frame::NONE
                                .fill(skin.stage_card)
                                .corner_radius(8.0 * s)
                                .inner_margin(egui::Margin::symmetric(
                                    (10.0 * s).round() as i8,
                                    (5.0 * s).round() as i8,
                                ))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    split_row_right_first(
                                        ui,
                                        20.0 * s,
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(sender)
                                                        .font(f_sender.clone())
                                                        .color(skin.text_primary),
                                                )
                                                .truncate(),
                                            );
                                        },
                                        |ui| {
                                            if let Some(code) = item.otp_code.as_deref() {
                                                if chip_button(
                                                    ui,
                                                    l_loc(loc, "复制验证码", "Copy Code"),
                                                    true,
                                                )
                                                .clicked()
                                                {
                                                    commands.push(StageCommand::CopyOtp(
                                                        code.to_owned(),
                                                    ));
                                                    *close_drawer = true;
                                                }
                                            }
                                            if !rel.is_empty() {
                                                ui.label(
                                                    egui::RichText::new(rel)
                                                        .font(f_meta.clone())
                                                        .color(skin.text_muted),
                                                );
                                            }
                                        },
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(subject)
                                                .font(f_meta.clone())
                                                .color(skin.text_secondary),
                                        )
                                        .truncate(),
                                    );
                                });
                            ui.add_space(4.0 * s);
                        }
                    }
                });
        }
    }
}

fn render_yarn_shelf_section(
    ui: &mut egui::Ui,
    daily: &mut DailyState,
    skin: &DesktopSkinPalette,
    s: f32,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) {
    let loc = active_locale(ui.ctx());
    // 1. 毛线球文件暂存篮（拖入暂存，按住拖出复制，绝不误删原文件）
    let f_sec = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
    split_row_right_first(
        ui,
        22.5 * s,
        |ui| {
            let hdr_txt = if loc.is_english() {
                format!("Shelf ({}) · Drag out to share", daily.shelf_files.len())
            } else {
                format!("暂存文件（{}）· 可拖出到微信/桌面", daily.shelf_files.len())
            };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(hdr_txt)
                        .font(f_sec)
                        .color(skin.text_secondary),
                )
                .truncate(),
            );
        },
        |ui| {
            if chip_button(ui, l_loc(loc, "+ 选文件", "+ Files"), false).clicked() {
                commands.push(StageCommand::PickShelfFiles);
            }
        },
    );

    if daily.shelf_files.is_empty() {
        let f_empty = tfont(Surface::Stage, TypeRole::Callout, s);
        egui::Frame::NONE
            .fill(skin.sage_soft)
            .corner_radius(8.0 * s)
            .inner_margin(egui::Margin::symmetric(
                (10.0 * s).round() as i8,
                (6.0 * s).round() as i8,
            ))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(l_loc(
                        loc,
                        "把桌面上的常用文档拖到进宝或收纳面板，进宝帮你收着~",
                        "Drop files onto your pet or here to keep them handy.",
                    ))
                    .font(f_empty)
                    .color(skin.sage),
                );
            });
    } else {
        let mut remove_idx: Option<usize> = None;
        let f_file = tfont_w(Surface::Stage, TypeRole::Body, Weight::Medium, s);
        egui::ScrollArea::vertical()
            .id_salt("yarn_files_scroll")
            .max_height(68.0 * s)
            .show(ui, |ui| {
                for (i, path) in daily.shelf_files.iter().enumerate() {
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(l_loc(loc, "文件", "File"));
                    let mut open_clicked = false;
                    let mut reveal_clicked = false;
                    split_row_right_first(
                        ui,
                        23.0 * s,
                        |ui| {
                            let drag_resp = ui
                                .add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("▪ {name}"))
                                            .font(f_file.clone())
                                            .color(skin.text_primary),
                                    )
                                    .truncate()
                                    .sense(Sense::click_and_drag()),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if drag_resp.drag_started() {
                                drag_file_out(path);
                                // 原生模态 SHDoDragDrop 会消化鼠标左键松开消息，返回后必须重置 egui 指针状态避免粘连
                                ui.ctx().input_mut(|i| i.pointer = Default::default());
                            } else if drag_resp.clicked() {
                                open_clicked = true;
                            }
                        },
                        |ui| {
                            if drawer_micro_btn(ui, "×", true, skin, s).clicked() {
                                remove_idx = Some(i);
                            }
                            if drawer_micro_btn(ui, l_loc(loc, "目录", "Folder"), false, skin, s)
                                .clicked()
                            {
                                reveal_clicked = true;
                            }
                        },
                    );
                    if open_clicked {
                        open_file_or_reveal(path, false);
                        *close_drawer = true;
                    } else if reveal_clicked {
                        open_file_or_reveal(path, true);
                        *close_drawer = true;
                    }
                }
            });
        if let Some(idx) = remove_idx {
            daily.shelf_files.remove(idx);
            daily.save();
        }
    }
}

fn yarn_todo_schedule_label(item: &crate::config::TodoItem, loc: AppLocale) -> String {
    if !loc.is_english() {
        return item.schedule_label();
    }
    let m = item.repeat_mask & 0b0111_1111;
    match m {
        0 => "Once".into(),
        0b0111_1111 => "Daily".into(),
        0b0001_1111 => "Wkdays".into(),
        0b0110_0000 => "Wkends".into(),
        _ => {
            const NAMES: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
            let parts: Vec<&str> = (0..7)
                .filter(|b| (m & (1 << b)) != 0)
                .map(|b| NAMES[b])
                .collect();
            parts.join("·")
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_yarn_daily_todo_section(
    ui: &mut egui::Ui,
    now: DateTime<Local>,
    settings: &Settings,
    daily: &mut DailyState,
    todo_draft: &mut String,
    todo_repeat_daily: &mut bool,
    skin: &DesktopSkinPalette,
    s: f32,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) -> bool {
    let loc = active_locale(ui.ctx());
    let mut editing = false;
    // 2. 轻量每日待办（支持每日自动循环恢复，如“晚上回家铲屎换水”）
    let today_date = now.date_naive();
    let today_str = now.format("%Y-%m-%d").to_string();

    let mut enter_submit = false;
    let mut btn_submit = false;
    let on_caramel = ensure_contrast_over(skin.on_accent, skin.caramel, 4.5);
    split_row_right_first(
        ui,
        26.0 * s,
        |ui| {
            let ew = ui.available_width().max(72.0 * s);
            let edit = ui.add_sized(
                [ew, 25.0 * s],
                egui::TextEdit::singleline(todo_draft)
                    .hint_text(l_loc(loc, "记一条待办（回车添加）…", "Add a task (Enter)…")),
            );
            editing |= edit.has_focus()
                || ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
            enter_submit = !ui.ctx().viewport(|v| v.ime_owns_keys)
                && edit.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
        },
        |ui| {
            btn_submit =
                pill_action_button(ui, l_loc(loc, "添加", "Add"), skin.caramel, on_caramel)
                    .clicked();
            let mode_lbl = if *todo_repeat_daily {
                l_loc(loc, "每天", "Daily")
            } else {
                l_loc(loc, "单次", "Once")
            };
            if chip_button(ui, mode_lbl, *todo_repeat_daily).clicked() {
                *todo_repeat_daily = !*todo_repeat_daily;
            }
        },
    );
    if enter_submit || btn_submit {
        let mask = if *todo_repeat_daily { 0b0111_1111 } else { 0 };
        daily.add_todo(todo_draft, mask);
    }

    ui.add_space(4.0 * s);
    let mut delete_todo: Option<usize> = None;
    let mut edits = Vec::new();
    let f_todo = tfont(Surface::Stage, TypeRole::Body, s);
    let f_loop = tfont(Surface::Stage, TypeRole::Caption, s);
    egui::ScrollArea::vertical()
        .id_salt("yarn_todos_scroll")
        .max_height(74.0 * s)
        .show(ui, |ui| {
            for (idx, item) in daily.todos.iter().enumerate() {
                if !item.scheduled_on(today_date) {
                    continue;
                }
                let mut done = item.is_done(&today_str);
                let was_done = done;
                let repeating = item.is_repeating();
                let remind_time = item.normalized_remind_time();
                let due_undone = !was_done
                    && item.is_due_undone(
                        today_date,
                        &today_str,
                        (now.hour() * 60 + now.minute()) as u16,
                    );
                split_row_right_first(
                    ui,
                    22.5 * s,
                    |ui| {
                        if drawer_check_circle(ui, &mut done, skin, s) {
                            edits.push(TodoEdit::Toggle(idx));
                        }
                        let txt = egui::RichText::new(&item.text).font(f_todo.clone());
                        ui.add(
                            egui::Label::new(if done {
                                txt.strikethrough().color(skin.text_secondary)
                            } else {
                                txt.color(skin.text_primary)
                            })
                            .truncate(),
                        );
                    },
                    |ui| {
                        if drawer_micro_btn(ui, "×", true, skin, s).clicked() {
                            delete_todo = Some(idx);
                        }
                        if let Some(rt) = remind_time.as_deref() {
                            let badge = if item.nag_until_done {
                                if loc.is_english() {
                                    format!("{rt}·Nag")
                                } else {
                                    format!("{rt}·催")
                                }
                            } else {
                                rt.to_owned()
                            };
                            let col = if due_undone {
                                skin.coral
                            } else if was_done {
                                skin.text_muted
                            } else {
                                skin.caramel
                            };
                            ui.label(
                                egui::RichText::new(badge)
                                    .font(f_loop.clone())
                                    .color(col),
                            );
                        }
                        if repeating {
                            ui.label(
                                egui::RichText::new(yarn_todo_schedule_label(item, loc))
                                    .font(f_loop.clone())
                                    .color(skin.sage),
                            );
                        }
                    },
                );
            }
        });
    if let Some(idx) = delete_todo {
        edits.push(TodoEdit::Remove(idx));
    }
    daily.edit_todos(&today_str, edits);

    ui.add_space(6.0 * s);
    let mut toggle_compact = false;
    let mut toggle_peek = false;
    let mut open_settings_clicked = false;
    split_row_right_first(
        ui,
        26.0 * s,
        |ui| {
            let mode_lbl = if settings.compact_mode {
                l_loc(loc, "完整小窝", "Full Nest")
            } else {
                l_loc(loc, "单猫模式", "Pet Only")
            };
            if chip_button(ui, mode_lbl, false).clicked() {
                toggle_compact = true;
            }
            let peek_lbl = if settings.edge_dock.is_some() {
                l_loc(loc, "唤回桌面", "Undock")
            } else {
                l_loc(loc, "贴边探头", "Edge Peek")
            };
            if chip_button(ui, peek_lbl, settings.edge_dock.is_some()).clicked() {
                toggle_peek = true;
            }
        },
        |ui| {
            if chip_button(ui, l_loc(loc, "打开小本本…", "Settings…"), true).clicked() {
                open_settings_clicked = true;
            }
        },
    );
    if toggle_compact {
        commands.push(StageCommand::ToggleCompactMode);
        *close_drawer = true;
    } else if toggle_peek {
        commands.push(StageCommand::ToggleEdgeDock);
        *close_drawer = true;
    } else if open_settings_clicked {
        commands.push(StageCommand::OpenSettings(None));
        *close_drawer = true;
    }

    editing
}
