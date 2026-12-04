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
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let (settings_section, settings_label) = match *yarn_subtab {
        1 => (SettingsSection::Clipboard, "剪贴板设置"),
        2 => (SettingsSection::Mail, "验证码设置"),
        _ => (SettingsSection::Shelf, "置物架设置"),
    };
    let paw_style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    drawer_header(
        ui,
        "收纳 · 暂存 · 剪贴板 · 验证码",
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
            (0u8, format!("文件与待办 ({})", daily.shelf_files.len())),
            (1u8, format!("安全剪贴板 ({clip_cnt})")),
            (2u8, format!("验证码 ({})", mail_snap.recent_otps.len())),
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
    let mut editing = false;
    let mut h = clip_svc.lock();
    let f_note = tfont(Surface::Stage, TypeRole::Callout, s);
    if !settings.safe_clipboard_enabled {
        ui.label(
            egui::RichText::new("安全剪贴板记录已关闭，可在「助手设置」中开启。")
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
                    egui::RichText::new(
                        "复制文字或图片后会自动收纳在这里（自动过滤 1Password / Bitwarden 等密码管理器敏感项）~",
                    )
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
                    egui::TextEdit::singleline(clip_search).hint_text("搜索剪贴板关键词…"),
                );
                editing |= search_resp.has_focus()
                    || ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
            },
            |ui| {
                if drawer_micro_btn(ui, "清空未置顶", false, skin, s).clicked() {
                    h.clear_recent();
                }
                if has_clip_query && drawer_micro_btn(ui, "清除", false, skin, s).clicked() {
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
                        |image| format!("图片 {}×{}", image.width, image.height),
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
                                                    ClipKind::Color(_, _, _) => "色",
                                                    ClipKind::Url { .. } => "链",
                                                    ClipKind::Code => "码",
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
                                                format!("{preview} +{lines}行")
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
                                            if drawer_micro_btn(ui, "贴回", false, skin, s)
                                                .clicked()
                                            {
                                                paste_txt = Some(entry.clone());
                                            }
                                            if drawer_micro_btn(
                                                ui,
                                                if entry.pinned { "取消" } else { "置顶" },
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
                commands.push(StageCommand::NotifyCopied("已复制剪贴板内容"));
            } else {
                commands.push(StageCommand::NotifyCopied("复制失败，请重试"));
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
    };

    if !settings.mail_otp.enabled
        || email.is_empty()
        || matches!(
            mail_snap.phase,
            MailConnectionPhase::Disabled | MailConnectionPhase::NeedsConfig
        )
    {
        let note = if !settings.mail_otp.enabled {
            "开启邮箱验证码守护后，收到登录/校验邮件时进宝会自动叼来验证码，复制或满 60 秒后自动打码防窥~"
        } else if email.is_empty() {
            "还没填好收信邮箱，请先在设置中填写邮箱地址和客户端授权码~"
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
                if pill_action_button(ui, "去设置邮箱…", skin.caramel, on_caramel).clicked() {
                    commands.push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                    *close_drawer = true;
                }
            });
    } else if mail_snap.phase == MailConnectionPhase::Error {
        let err_col = ensure_contrast_over(skin.coral, skin.stage_card, 4.5);
        let heading = if mail_snap.badge_text.trim().is_empty() {
            "邮箱连接异常"
        } else {
            mail_snap.badge_text.trim()
        };
        let detail = mail_snap.resolved_detail().trim();
        let detail = if detail.is_empty() {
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
                    if pill_action_button(ui, "立即查信", skin.caramel, on_caramel).clicked() {
                        commands.push(StageCommand::PollMailNow);
                    }
                    if chip_button(ui, "检查设置", false).clicked() {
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
                    egui::RichText::new("正在连接邮箱…")
                        .font(f_title)
                        .color(skin.caramel),
                );
                if !detail.is_empty() {
                    ui.add_space(3.0 * s);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(detail)
                                .font(f_otp_note)
                                .color(skin.text_secondary),
                        )
                        .wrap(),
                    );
                }
                ui.add_space(6.0 * s);
                if chip_button(ui, "去设置", false).clicked() {
                    commands.push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                    *close_drawer = true;
                }
            });
    } else {
        let status_txt = match mail_snap.inbox_total {
            Some(total) => format!("{email} · 收件箱 {total} 封"),
            None => format!("{email} · 已连接"),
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
                if chip_button(ui, "立即查信", false).clicked() {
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
                            egui::RichText::new(
                                "已连接 · 正在后台只读守望新验证码邮件，点右上角「立即查信」可马上同步~",
                            )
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
                                        if chip_button(ui, "复制", !otp.copied).clicked() {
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
                                egui::RichText::new("最近邮件")
                                    .font(f_meta.clone())
                                    .color(skin.text_muted),
                            );
                            ui.add_space(2.0 * s);
                        }
                        for item in mail_snap.recent_mails.iter().take(10) {
                            let sender = if item.sender.trim().is_empty() {
                                "未知发件人"
                            } else {
                                item.sender.trim()
                            };
                            let raw_subject = if item.subject.trim().is_empty() {
                                "(无主题)"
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
                                                if chip_button(ui, "复制验证码", true).clicked()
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
    // 1. 毛线球文件暂存篮（拖入暂存，按住拖出复制，绝不误删原文件）
    let f_sec = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
    split_row_right_first(
        ui,
        22.5 * s,
        |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "暂存文件（{}）· 可拖出到微信/桌面",
                        daily.shelf_files.len()
                    ))
                    .font(f_sec)
                    .color(skin.text_secondary),
                )
                .truncate(),
            );
        },
        |ui| {
            if chip_button(ui, "+ 选文件", false).clicked() {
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
                    egui::RichText::new("把桌面上的常用文档拖到进宝或收纳面板，进宝帮你收着~")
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
                        .unwrap_or("文件");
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
                            if drawer_micro_btn(ui, "目录", false, skin, s).clicked() {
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
                egui::TextEdit::singleline(todo_draft).hint_text("记一条待办（回车添加）…"),
            );
            editing |= edit.has_focus()
                || ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
            enter_submit = !ui.ctx().viewport(|v| v.ime_owns_keys)
                && edit.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
        },
        |ui| {
            btn_submit = pill_action_button(ui, "添加", skin.caramel, on_caramel).clicked();
            let mode_lbl = if *todo_repeat_daily { "每天" } else { "单次" };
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
                                format!("{rt}·催")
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
                                egui::RichText::new(item.schedule_label())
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
                "完整小窝"
            } else {
                "单猫模式"
            };
            if chip_button(ui, mode_lbl, false).clicked() {
                toggle_compact = true;
            }
            let peek_lbl = if settings.edge_dock.is_some() {
                "唤回桌面"
            } else {
                "贴边探头"
            };
            if chip_button(ui, peek_lbl, settings.edge_dock.is_some()).clicked() {
                toggle_peek = true;
            }
        },
        |ui| {
            if chip_button(ui, "打开小本本…", true).clicked() {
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
