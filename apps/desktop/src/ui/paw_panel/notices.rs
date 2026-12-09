//! 待处理提醒清单与收起态单条快捷操作。

use super::*;
use crate::ui::theme::tfont_w;
use std::borrow::Cow;

enum NoticeChoice {
    Primary,
    Snooze,
    Dismiss,
}

/// 顶部收起态单条轻提醒在胶囊本体内原地变形展示（避免弹出旧版「待处理提醒」下拉清单）。
pub(super) fn select_inline_quick_notice<'a>(
    bag: &'a PawBagSummary,
    selected_key: Option<&str>,
) -> Option<&'a PawBagPendingItem> {
    let candidate = selected_key
        .and_then(|key| {
            bag.items
                .iter()
                .find(|item| super::bag_events::bag_item_matches_key(item, key))
        })
        .or_else(|| (bag.items.len() == 1).then(|| &bag.items[0]))?;
    (!candidate.is_messenger()).then_some(candidate)
}

pub(super) fn inline_notice_title(item: &PawBagPendingItem) -> Cow<'_, str> {
    match &item.action {
        PawBagAction::CopyOtp(code) if !code.trim().is_empty() => {
            Cow::Owned(format!("邮箱验证码 {}", code.trim()))
        }
        PawBagAction::CopyOtp(_) => Cow::Borrowed("邮箱验证码"),
        PawBagAction::CompleteTodo(_) => {
            if let Some(rest) = item.summary.trim().strip_prefix("定时 ") {
                let hhmm = rest
                    .split([' ', '·'])
                    .next()
                    .map(str::trim)
                    .unwrap_or("");
                if !hhmm.is_empty()
                    && Settings::parse_hhmm(hhmm).is_some()
                    && !item.title.contains(hhmm)
                {
                    return Cow::Owned(format!("{} · {hhmm}", item.title));
                }
            }
            Cow::Borrowed(item.title.as_str())
        }
        _ => Cow::Borrowed(item.title.as_str()),
    }
}

impl PawPanelState {
    pub(super) fn notice_can_snooze(&self, item: &PawBagPendingItem) -> bool {
        item.reminder_id.is_some()
            || (item.can_snooze_bubble
                && (!self.reminders_managed || self.reminder_action_key(item).is_some()))
    }

    pub(super) fn execute_notice_snooze(
        &mut self,
        item: &PawBagPendingItem,
        out: &mut PawFrameOutput,
    ) {
        if let Some(id) = &item.reminder_id {
            out.commands.push(StageCommand::SnoozeReminder {
                id: id.clone(),
                secs: DEFAULT_SNOOZE_SECS,
            });
        } else if item.can_snooze_bubble {
            if let Some(key) = self.reminder_action_key(item) {
                out.commands.push(StageCommand::ResolveReminder {
                    key: key.to_owned(),
                    action: Box::new(StageCommand::SnoozeActiveBubble),
                });
            } else if let Some(key) = &self.reminder_dispatch_key {
                out.commands.push(StageCommand::ResolveReminder {
                    key: key.clone(),
                    action: Box::new(StageCommand::SnoozeActiveBubble),
                });
            } else {
                out.commands.push(StageCommand::SnoozeActiveBubble);
            }
        }
    }

    pub(super) fn execute_notice_dismiss(
        &mut self,
        item: &PawBagPendingItem,
        out: &mut PawFrameOutput,
    ) {
        if let Some(id) = &item.reminder_id {
            out.commands.push(StageCommand::DismissReminder { id: id.clone() });
        } else if matches!(item.action, PawBagAction::OpenMessenger(_)) {
            self.execute_ignore_messenger(item, out);
        } else if self.retained_notices.iter().any(|entry| entry.key == item.key) {
            let key = item.key.clone();
            self.forget_retained_notice(&key);
            out.commands.push(StageCommand::DismissReminder { id: key });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_reminder_rows(
        &mut self,
        ui: &mut egui::Ui,
        bag: &PawBagSummary,
        selected: Option<&PawBagPendingItem>,
        default_tab: PawTab,
        full_page: bool,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let quick = !full_page && selected.is_some_and(is_quick_health_notice);
        let single_only = !full_page && selected.is_some();
        let selected_key = selected.map(|item| item.key.as_str());
        let rest = bag.items.iter().filter(|item| Some(item.key.as_str()) != selected_key);
        let limit = if single_only { 1 } else { bag.items.len() };

        let choice = ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.5 * s;
            let mut chosen = None;
            for item in selected.into_iter().chain(rest).take(limit) {
                let dismiss = !quick
                    && (item.reminder_id.is_some()
                        || (item.is_messenger()
                            && matches!(item.action, PawBagAction::OpenMessenger(_))));
                let snooze = item.reminder_id.is_some()
                    || (item.can_snooze_bubble && self.reminder_action_key(item).is_some());
                let focus = !single_only && Some(item.key.as_str()) == selected_key;
                let clicked = ui.push_id(&item.key, |ui| {
                    let fill = if single_only {
                        Color32::TRANSPARENT
                    } else if focus {
                        skin.selection_fill
                    } else {
                        skin.stage_card
                    };
                    let stroke = if single_only {
                        Stroke::NONE
                    } else if focus {
                        Stroke::new((1.0_f32 * s).max(1.0_f32), mix_rgb(fill, skin.caramel, 0.55))
                    } else {
                        Stroke::new((1.0_f32 * s).max(1.0_f32), skin.stage_border)
                    };
                    egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(9.0 * s)
                        .inner_margin(if single_only {
                            egui::Margin::ZERO
                        } else {
                            egui::Margin::symmetric((8.0 * s) as i8, (5.5 * s) as i8)
                        })
                        .show(ui, |ui| {
                            draw_notice_row(ui, item, quick, dismiss, snooze, &skin, s)
                        })
                        .inner
                }).inner;
                if let Some(click) = clicked {
                    chosen = Some((item, click));
                }
            }
            chosen
        }).inner;

        if let Some((item, action)) = choice {
            if selected_key == Some(item.key.as_str()) && !matches!(action, NoticeChoice::Primary) {
                self.notice_popover_item = None;
                self.notice_popover_open = false;
            }
            match action {
                NoticeChoice::Primary => {
                    self.execute_reminder_item(item.clone(), default_tab, full_page, close_now, out);
                }
                NoticeChoice::Snooze => {
                    self.execute_notice_snooze(item, out);
                }
                NoticeChoice::Dismiss => {
                    self.execute_notice_dismiss(item, out);
                }
            }
        }
    }

    /// 展开态顶栏右上角提醒图标的悬停极简预览胶囊（非交互，仅提示标题与点击行为）。
    pub(super) fn render_header_notice_hover_pill(
        &self,
        ctx: &egui::Context,
        panel_rect: Rect,
        hdr_sep_y: f32,
        body: &PawPanelBodyData<'_>,
        hovered_notice: Option<&(PawBagPendingItem, Rect)>,
        s: f32,
    ) {
        if !body.settings.paw_treasure_bag_events || self.reminders_page_open {
            return;
        }
        let Some((item, icon_rect)) = hovered_notice else {
            return;
        };

        let skin = active_desktop_skin(ctx);
        let card_fill = if skin.is_dark {
            Color32::from_rgba_unmultiplied(
                skin.surface.r().saturating_add(14),
                skin.surface.g().saturating_add(14),
                skin.surface.b().saturating_add(16),
                248,
            )
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 250)
        };
        let card_border = if skin.outer_border.a() == 255 {
            skin.outer_border
        } else {
            skin.stage_border
        };
        let primary_ink = ensure_contrast_over(skin.text_primary, card_fill, 4.5);
        let secondary_ink = ensure_contrast_over(skin.text_secondary, card_fill, 4.5);

        let title = inline_notice_title(item);
        let hint = if item.is_messenger() {
            "点击打开"
        } else {
            "点击查看"
        };
        let max_pill_w = (panel_rect.width() - 20.0 * s).clamp(110.0 * s, 248.0 * s);
        let pill_h = 22.0 * s;
        let pill_y = (hdr_sep_y + 3.0 * s).min(panel_rect.bottom() - pill_h - 6.0 * s);

        let (title_g, hint_g) = ctx.fonts(|fonts| {
            let hint_g = fonts.layout_no_wrap(
                format!("· {hint}"),
                tfont(Surface::Panel, TypeRole::Caption, s),
                secondary_ink,
            );
            let max_title_w = (max_pill_w - 18.0 * s - hint_g.size().x - 4.0 * s).max(40.0 * s);
            let mut job = egui::text::LayoutJob::simple_singleline(
                title.into_owned(),
                tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
                primary_ink,
            );
            job.wrap = egui::text::TextWrapping {
                max_width: max_title_w,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            (fonts.layout_job(job), hint_g)
        });
        let pill_w = (title_g.size().x + hint_g.size().x + 20.0 * s).min(max_pill_w);
        let min_x = panel_rect.left() + 10.0 * s;
        let max_x = (panel_rect.right() - 10.0 * s - pill_w).max(min_x);
        let pill_x = (icon_rect.right() + 4.0 * s - pill_w).clamp(min_x, max_x);
        let r = Rect::from_min_size(Pos2::new(pill_x, pill_y), Vec2::new(pill_w, pill_h));
        let rad = pill_h * 0.5;
        let painter = ctx.layer_painter(egui::LayerId::new(
            Order::Tooltip,
            Id::new("peeko_header_notice_hover_pill"),
        ));
        let shadow_slot = reserve_card_shadow(&painter);
        painter.rect_filled(r, rad, card_fill);
        painter.rect_stroke(
            r,
            rad,
            Stroke::new((0.9_f32 * s).max(0.85_f32), card_border),
            StrokeKind::Inside,
        );
        commit_card_shadow(&painter, shadow_slot, r, rad);
        let tx = r.left() + 8.0 * s;
        let tw = title_g.size().x;
        paint_crisp_galley(
            &painter,
            Pos2::new(tx, r.center().y - title_g.size().y * 0.5),
            title_g,
            primary_ink,
        );
        paint_crisp_galley(
            &painter,
            Pos2::new(tx + tw + 4.0 * s, r.center().y - hint_g.size().y * 0.5),
            hint_g,
            secondary_ink,
        );
    }
}

fn draw_notice_row(
    ui: &mut egui::Ui,
    item: &PawBagPendingItem,
    quick: bool,
    dismiss: bool,
    snooze: bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> Option<NoticeChoice> {
    let show_summary = !quick && !item.summary.is_empty() && item.summary != item.title;
    let separate_actions = !quick && (dismiss || snooze);
    let title = if matches!(item.action, PawBagAction::CopyOtp(_)) {
        "邮箱验证码"
    } else {
        item.title.as_str()
    };
    let mut picked = None;
    if separate_actions {
        ui.horizontal(|ui| notice_title(ui, item, title, skin, s));
        // The title gets the full width. Optional details stay next to the actions.
        split_row(ui, 25.5 * s, |ui| {
            if show_summary {
                workbench_text(ui, item.summary.as_str(), 11.0, Weight::Regular, skin.text_secondary);
            }
        }, |ui| {
            picked = notice_actions(ui, item, dismiss, snooze, s);
        });
    } else {
        split_row(ui, if quick { 25.5 * s } else { 27.5 * s }, |ui| {
            notice_title(ui, item, title, skin, s);
        }, |ui| {
            picked = notice_actions(ui, item, dismiss, snooze, s);
        });
        if show_summary {
            ui.horizontal(|ui| {
                ui.add_space(24.0 * s);
                workbench_text(ui, item.summary.as_str(), 11.0, Weight::Regular, skin.text_secondary);
            });
        }
    }
    picked
}

fn notice_title(
    ui: &mut egui::Ui,
    item: &PawBagPendingItem,
    title: &str,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let (icon, _) = ui.allocate_exact_size(Vec2::splat(20.0 * s), Sense::hover());
    paint_semantic_event_badge(ui.painter(), icon.center(), 9.4 * s, item.icon, 1.0, item.is_messenger());
    workbench_text(ui, title, 12.4, Weight::Semibold, skin.text_primary);
}

fn notice_actions(
    ui: &mut egui::Ui,
    item: &PawBagPendingItem,
    dismiss: bool,
    snooze: bool,
    s: f32,
) -> Option<NoticeChoice> {
    ui.spacing_mut().item_spacing.x = 4.0 * s;
    let mut choice = None;
    let primary_lbl = if !item.action_label.is_empty() {
        Some(item.action_label.as_str())
    } else if item.action == PawBagAction::DismissOnly && !dismiss {
        Some("知道了")
    } else {
        None
    };
    if let Some(label) = primary_lbl {
        if paw_primary_button(ui, label).clicked() {
            choice = Some(NoticeChoice::Primary);
        }
    }
    if snooze && panel_borderless_chip(ui, "稍后", false, s).clicked() {
        choice = Some(NoticeChoice::Snooze);
    }
    if dismiss && panel_borderless_chip(ui, "忽略", false, s).clicked() {
        choice = Some(NoticeChoice::Dismiss);
    }
    choice
}

