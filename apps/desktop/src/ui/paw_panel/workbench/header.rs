//! 百宝袋展开态顶栏渲染：左区身份/标题/内联徽章、中区日期时钟与右区上下文动作。

use super::super::clipboard_tab::clipboard_page_theme;
use super::super::shelf_tab::shelf_page_theme;
use super::super::tab_helpers::galley_baseline_y;
use super::super::*;
use super::header_controls::{
    header_action_pill_right, header_action_pill_right_inner, header_gear_at,
    toolbox_plugin_manager_button, weather_refresh_button, TOOLBOX_HEADER_BLUE,
};
use super::{workbench_settings_command, WorkbenchHeaderZones};
use crate::ui::i18n::{active_locale, format_short_date, l, l_loc, AppLocale};
use chrono::Datelike;

fn localize_toolbox_header_title(title: &'static str, loc: AppLocale) -> &'static str {
    if !loc.is_english() {
        return title;
    }
    match title {
        "小工具" => "Toolbox",
        "插件管理" => "Plugins",
        "编辑纪念日" => "Edit Event",
        "新增纪念日" => "New Event",
        "纪念日" => "Countdowns",
        "敲木鱼" => "Wooden Fish",
        "便签" => "Notes",
        "薪资设置" => "Pay Settings",
        "每秒收入" => "Live Pay",
        "秒表" => "Stopwatch",
        "调音规则" => "Audio Rules",
        "应用音量" => "App Volume",
        "区域截图" => "Screenshot",
        "截图设置" => "Shot Settings",
        "窗口图钉" => "Window Pin",
        "图钉设置" => "Pin Settings",
        _ => title,
    }
}

fn localize_toolbox_pill_label(label: &'static str, loc: AppLocale) -> &'static str {
    if !loc.is_english() {
        return label;
    }
    match label {
        "百宝袋显示" => "Pin Pill",
        "完成" => "Done",
        "规则" => "Rules",
        "设置" => "Settings",
        _ => label,
    }
}

fn stock_header_status_badge(
    snap: Option<&crate::assist::stock_watch::StockStateSnapshot>,
    loc: AppLocale,
) -> (&'static str, bool) {
    use crate::assist::stock_watch::{DataFreshness, TradingSession};
    let Some(snap) = snap else {
        return (l_loc(loc, "休市", "Closed"), false);
    };
    let has_live = snap
        .quotes
        .values()
        .any(|q| q.freshness == DataFreshness::Live);
    let has_err = snap
        .quotes
        .values()
        .any(|q| q.freshness == DataFreshness::Error)
        || (snap.last_error.is_some() && !has_live);
    if has_err {
        return (l_loc(loc, "连接异常", "Offline"), true);
    }
    let has_stale = snap
        .quotes
        .values()
        .any(|q| q.freshness == DataFreshness::Stale);
    if has_stale {
        return (l_loc(loc, "缓存", "Cached"), true);
    }
    match snap.session {
        TradingSession::PreMarket => (l_loc(loc, "盘前", "Pre"), false),
        TradingSession::Morning | TradingSession::Afternoon => (l_loc(loc, "交易中", "Live"), false),
        TradingSession::MiddayBreak => (l_loc(loc, "午休", "Break"), false),
        TradingSession::Closed
        | TradingSession::Weekend
        | TradingSession::Holiday
        | TradingSession::Unknown => (l_loc(loc, "休市", "Closed"), false),
    }
}

fn header_stamp_baseline(center_y: f32, date: Option<&egui::Galley>, time: &egui::Galley) -> f32 {
    let mut top = time.mesh_bounds.min.y - galley_baseline_y(time);
    let mut bottom = time.mesh_bounds.max.y - galley_baseline_y(time);
    if let Some(date) = date {
        let baseline = galley_baseline_y(date);
        top = top.min(date.mesh_bounds.min.y - baseline);
        bottom = bottom.max(date.mesh_bounds.max.y - baseline);
    }
    center_y - (top + bottom) * 0.5
}

fn paint_header_stamp(
    painter: &egui::Painter,
    x: f32,
    baseline: f32,
    galley: std::sync::Arc<egui::Galley>,
    ink: Color32,
) {
    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let origin = Pos2::new((x * ppp).round() / ppp, baseline - galley_baseline_y(&galley));
    painter.galley(origin, galley, ink);
}

struct HeaderRightActionsResult {
    min_x: f32,
    hovered_notice: Option<(PawBagPendingItem, Rect)>,
}

struct HeaderLeftIdentityResult {
    orb_rect: Rect,
    back_from_inbox: bool,
    selected_tab: Option<PawTab>,
    draw_date: bool,
    draw_time: bool,
    draw_bell: bool,
    group_x: f32,
}

impl PawPanelState {
    /// 渲染百宝袋顶栏（`height = 24.0 * s`）：
    /// - 左区显示百宝袋徽章、当前页面标题和该页的常用操作。
    /// - 中区：日期与时间 `"{M}月{D}日 周{一..日}  {HH}:{MM}"` + 待处理提醒小铃铛红点；
    /// - 右区：上下文轻量动作（刷新/返回）+ 固定图钉 + 渐开线设置齿轮。
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui::paw_panel) fn render_workbench_header(
        &mut self,
        ui: &mut egui::Ui,
        enabled_tabs: &[PawTab],
        body: &mut PawPanelBodyData<'_>,
        style: &PawCushionStyle,
        is_top_fixed: bool,
        gesture_owns_click: bool,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) -> WorkbenchHeaderZones {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let inbox = self.reminders_page_open;
        let tab = self.active_tab;
        let reduce_motion = body.settings.paw_reduce_motion;
        let now = body.now;
        let pending_count = if body.settings.paw_treasure_bag_events {
            body.bag.items.len()
        } else {
            0
        };
        let _unreads_count = if body.settings.paw_treasure_bag_events {
            body.unreads_count
        } else {
            0
        };

        let hdr_h = 24.0 * s;
        let (hdr_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), hdr_h), Sense::hover());
        let cy = hdr_rect.center().y;

        let mut controls: Vec<Rect> = Vec::with_capacity(6);

        let calendar_theme = (!inbox && self.active_plugin_id.is_none() && tab == PawTab::Calendar)
            .then(|| super::super::calendar_tab::calendar_page_theme(body.settings.desktop_skin, &skin));
        let date_ink = calendar_theme.map_or(skin.text_secondary, |theme| theme.secondary);
        let time_ink = calendar_theme.map_or(skin.text_primary, |theme| theme.primary);

        let loc = active_locale(ui.ctx());
        let date_text = if loc.is_english() {
            let weekday_en = match now.weekday() {
                chrono::Weekday::Mon => "Mon",
                chrono::Weekday::Tue => "Tue",
                chrono::Weekday::Wed => "Wed",
                chrono::Weekday::Thu => "Thu",
                chrono::Weekday::Fri => "Fri",
                chrono::Weekday::Sat => "Sat",
                chrono::Weekday::Sun => "Sun",
            };
            format!("{weekday_en}, {}", format_short_date(loc, now.date_naive()))
        } else {
            let weekday_cn = match now.weekday() {
                chrono::Weekday::Mon => "一",
                chrono::Weekday::Tue => "二",
                chrono::Weekday::Wed => "三",
                chrono::Weekday::Thu => "四",
                chrono::Weekday::Fri => "五",
                chrono::Weekday::Sat => "六",
                chrono::Weekday::Sun => "日",
            };
            format!("{}月{}日 周{}", now.month(), now.day(), weekday_cn)
        };
        let date = ui.painter().layout_no_wrap(
            date_text,
            tfont(Surface::Panel, TypeRole::Callout, s),
            date_ink,
        );
        let time = ui.painter().layout_no_wrap(
            now.format("%H:%M").to_string(),
            tfont(Surface::Panel, TypeRole::Headline, s),
            time_ink,
        );
        let date_gap = 6.5 * s;
        let time_width = time.size().x;
        let stamp_width = date.size().x + date_gap + time_width;
        let stamp_left = hdr_rect.center().x - stamp_width * 0.5;
        let stamp_right = stamp_left + stamp_width;
        // 待处理提醒全部并排展示在收起态胶囊上，展开面板顶栏不再展示「待处理提醒」铃铛入口。
        let show_bell = false;
        let bell_width = 0.0;

        let right = self.render_header_right_actions(
            ui,
            hdr_rect,
            cy,
            s,
            &skin,
            inbox,
            tab,
            calendar_theme,
            stamp_right,
            body,
            gesture_owns_click,
            &mut controls,
            close_now,
            out,
        );

        let left = self.render_header_left_identity(
            ui,
            hdr_rect,
            cy,
            s,
            &skin,
            inbox,
            tab,
            pending_count,
            reduce_motion,
            calendar_theme,
            time_ink,
            time_width,
            stamp_width,
            stamp_right,
            show_bell,
            bell_width,
            right.min_x,
            body,
            style,
            is_top_fixed,
            gesture_owns_click,
            &mut controls,
            out,
        );

        let open_inbox = self.render_header_center_stamp(
            ui,
            cy,
            s,
            &skin,
            left.group_x,
            left.draw_bell,
            bell_width,
            left.draw_time,
            left.draw_date,
            date,
            time,
            date_gap,
            date_ink,
            time_ink,
            &mut controls,
        );

        if left.back_from_inbox || open_inbox {
            self.set_reminders_page(open_inbox);
            out.animating = true;
        }
        if let Some(target) = left.selected_tab {
            self.switch_tab(target, enabled_tabs, out);
        }

        WorkbenchHeaderZones {
            controls,
            paw_orb: left.orb_rect,
            hovered_notice: right.hovered_notice,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_header_right_actions(
        &mut self,
        ui: &mut egui::Ui,
        hdr_rect: Rect,
        cy: f32,
        s: f32,
        skin: &DesktopSkinPalette,
        inbox: bool,
        tab: PawTab,
        calendar_theme: Option<super::super::calendar_tab::CalendarPageTheme>,
        stamp_right: f32,
        body: &PawPanelBodyData<'_>,
        gesture_owns_click: bool,
        controls: &mut Vec<Rect>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) -> HeaderRightActionsResult {
        let loc = active_locale(ui.ctx());
        let mut hovered_notice: Option<(PawBagPendingItem, Rect)> = None;
        // ==================== 1. 右区（自右向左排布） ====================
        let mut right_cursor = hdr_rect.right();
        if inbox {
            let close_sz = 20.0 * s;
            let close_rect = Rect::from_min_size(
                Pos2::new(right_cursor - close_sz, cy - close_sz * 0.5),
                Vec2::splat(close_sz),
            );
            let mut sub = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(close_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let close_resp = small_circle_btn(&mut sub, "×", s, l_loc(loc, "收起", "Close"));
            controls.push(close_rect.expand(2.0 * s));
            *close_now |= close_resp.clicked();
            right_cursor = close_rect.left() - 4.0 * s;
        }

        let gear_sz = 20.0 * s;
        let gear_rect = Rect::from_min_size(
            Pos2::new(right_cursor - gear_sz, cy - gear_sz * 0.5),
            Vec2::splat(gear_sz),
        );
        let gear = header_gear_at(ui, gear_rect, s, skin);
        controls.push(gear_rect.expand(2.0 * s));
        if gear.clicked() {
            out.commands.push(workbench_settings_command(
                tab,
                self.active_plugin_id.as_deref(),
                inbox,
            ));
            *close_now = true;
        }
        right_cursor = gear_rect.left() - 3.0 * s;
        let pin_rect = Rect::from_min_size(
            Pos2::new(right_cursor - gear_sz, cy - gear_sz * 0.5),
            Vec2::splat(gear_sz),
        );
        let pin = ui
            .interact(pin_rect, ui.id().with("peeko_hdr_pin"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        pin.widget_info(|| {
            let label = if self.pinned_open {
                l_loc(loc, "取消固定", "Unpin")
            } else {
                l_loc(loc, "固定百宝袋", "Pin panel")
            };
            egui::WidgetInfo::selected(egui::WidgetType::Button, true, self.pinned_open, label)
        });
        if pin.clicked() && !gesture_owns_click {
            self.pinned_open = !self.pinned_open;
            ui.ctx().request_repaint();
        }
        let ink = if self.pinned_open {
            ui.painter().rect_filled(pin_rect.shrink(s), 6.0 * s, skin.selected_pill);
            crate::ui::island_paint::page_domain_colors(tab, skin).accent
        } else if pin.hovered() || pin.has_focus() {
            ui.painter().rect_filled(pin_rect.shrink(s), 6.0 * s, skin.hover_fill);
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let pin_active = ui.ctx().animate_bool_with_time(
            ui.id().with("peeko_hdr_pin_active"),
            self.pinned_open,
            if body.settings.paw_reduce_motion { 0.0 } else { 0.14 },
        );
        if (pin_active - f32::from(u8::from(self.pinned_open))).abs() > 0.005 {
            out.animating = true;
        }
        crate::ui::island_paint::paint_hold_pin_icon(
            ui.painter(),
            pin_rect.center(),
            10.8 * s,
            pin_active,
            ink,
        );
        controls.push(pin_rect.expand(1.5 * s));
        right_cursor = pin_rect.left() - 3.0 * s;

        if !inbox {
            // 1c. 当前分页专属轻量动作链接（仅内置分页渲染，插件页保持纯净顶栏）
            if self.active_plugin_id.is_none() {
                match tab {
                    PawTab::Weather => {
                        if body.settings.weather_enabled {
                            if self.weather_solar_open {
                                let b_resp = header_action_pill_right(
                                    ui,
                                    "hdr_weather_solar_back",
                                    &mut right_cursor,
                                    cy,
                                    l_loc(loc, "← 返回", "← Back"),
                                    None,
                                    false,
                                    s,
                                );
                                controls.push(b_resp.rect.expand(1.5 * s));
                                if b_resp.clicked() {
                                    self.weather_solar_open = false;
                                    self.invalidate_tab_measured_height(PawTab::Weather);
                                    self.refresh_panel_size_hint_for_active_page();
                                    out.animating = true;
                                }
                            } else {
                                let r_resp = weather_refresh_button(ui, &mut right_cursor, cy, s, skin);
                                controls.push(r_resp.rect.expand(1.5 * s));
                                if r_resp.clicked() {
                                    out.commands.push(StageCommand::RefreshWeather);
                                }
                            }
                        }
                    }
                    PawTab::Calendar if self.calendar_composer_open => {
                        let hint_ink = calendar_theme.map_or(skin.text_muted, |t| t.secondary);
                        let hint_g = ui.painter().layout_no_wrap(
                            l_loc(loc, "仅保存在本机", "Saved locally").to_owned(),
                            tfont(Surface::Panel, TypeRole::Footnote, s),
                            hint_ink,
                        );
                        let hint_x = right_cursor - hint_g.size().x - 2.0 * s;
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(hint_x, cy - hint_g.size().y * 0.5),
                            hint_g,
                            hint_ink,
                        );
                        right_cursor = hint_x - 4.0 * s;
                    }
                    PawTab::Stock => {
                        if body.settings.stock_watch.enabled
                            && matches!(self.stock_state.subview, stock_tab::StockSubview::Add) {
                                let b_resp = header_action_pill_right(
                                    ui,
                                    "hdr_stock_back",
                                    &mut right_cursor,
                                    cy,
                                    l_loc(loc, "← 返回", "← Back"),
                                    None,
                                    false,
                                    s,
                                );
                                controls.push(b_resp.rect.expand(1.5 * s));
                                if b_resp.clicked() {
                                    self.stock_state.return_home();
                                    self.invalidate_tab_measured_height(PawTab::Stock);
                                    self.refresh_panel_size_hint_for_active_page();
                                    out.animating = true;
                                }
                            }
                    }
                    PawTab::Toolbox => match self.toolbox_state.header_right_action() {
                        toolbox_tab::HeaderRightAction::None => {}
                        toolbox_tab::HeaderRightAction::PluginManager => {
                            let ppp = ui.ctx().pixels_per_point().max(0.5);
                            let sep_x = ((right_cursor - 0.5 * s) * ppp).round() / ppp;
                            let sep_half_h = 5.5 * s;
                            let sep_col = mix_rgb(skin.surface, skin.text_muted, 0.34);
                            ui.painter().line_segment(
                                [
                                    Pos2::new(sep_x, cy - sep_half_h),
                                    Pos2::new(sep_x, cy + sep_half_h),
                                ],
                                Stroke::new(1.0_f32, sep_col),
                            );
                            right_cursor -= 4.0 * s;

                            let pm_resp = toolbox_plugin_manager_button(
                                ui,
                                &mut right_cursor,
                                cy,
                                s,
                                skin,
                            );
                            controls.push(pm_resp.rect.expand(1.5 * s));
                            if pm_resp.clicked() && !gesture_owns_click {
                                self.toolbox_state.on_header_right_click();
                                ui.ctx().request_repaint();
                            }
                        }
                        toolbox_tab::HeaderRightAction::Pill {
                            id,
                            label,
                            min_label,
                            selected,
                        } => {
                            let resp = header_action_pill_right_inner(
                                ui,
                                ("hdr_tb_action", id),
                                &mut right_cursor,
                                cy,
                                localize_toolbox_pill_label(label, loc),
                                min_label.map(|m| localize_toolbox_pill_label(m, loc)),
                                selected,
                                Some(TOOLBOX_HEADER_BLUE),
                                false,
                                s,
                            );
                            controls.push(resp.rect.expand(1.5 * s));
                            if resp.clicked() && !gesture_owns_click {
                                self.toolbox_state.on_header_right_click();
                                ui.ctx().request_repaint();
                            }
                        }
                    },
                    _ => {}
                }
            }

            // 1d. 展开态顶栏同步保留未读提醒图标：悬停极简预览，聊天软件左键直达/右键忽略，其余提醒点击直接收起到胶囊态展示提醒
            if body.settings.paw_treasure_bag_events && !body.bag.items.is_empty() {
                let mut clicked_notice: Option<PawBagPendingItem> = None;
                let mut right_clicked_messenger: Option<PawBagPendingItem> = None;
                let max_icons = body.bag.items.len().min(4);
                let icon_sz = 20.0 * s;
                let min_x_guard = (hdr_rect.left() + 148.0 * s).max(stamp_right + 8.5 * s);
                for idx in (0..max_icons).rev() {
                    if right_cursor - icon_sz < min_x_guard {
                        break;
                    }
                    let item = &body.bag.items[idx];
                    let btn_rect = Rect::from_min_size(
                        Pos2::new(right_cursor - icon_sz, cy - icon_sz * 0.5),
                        Vec2::splat(icon_sz),
                    );
                    let resp = ui
                        .interact(
                            btn_rect.expand(1.5 * s),
                            ui.id().with(("peeko_hdr_notice_icon", idx, item.key.as_str())),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &item.title)
                    });
                    if resp.hovered() || resp.has_focus() {
                        ui.painter().circle_filled(
                            btn_rect.center(),
                            9.5 * s,
                            skin.hover_fill,
                        );
                    }
                    let badge_r = if matches!(
                        item.icon,
                        PawBagIcon::WeChat
                            | PawBagIcon::WeCom
                            | PawBagIcon::DingTalk
                            | PawBagIcon::Qq
                    ) {
                        8.2 * s
                    } else {
                        7.8 * s
                    };
                    paint_semantic_event_badge(
                        ui.painter(),
                        btn_rect.center(),
                        badge_r,
                        item.icon,
                        1.0,
                        item.is_messenger(),
                    );
                    controls.push(btn_rect.expand(2.0 * s));
                    if resp.hovered() {
                        hovered_notice = Some((item.clone(), btn_rect));
                    }
                    if !gesture_owns_click && resp.clicked() {
                        clicked_notice = Some(item.clone());
                    } else if !gesture_owns_click
                        && resp.secondary_clicked()
                        && matches!(item.action, PawBagAction::OpenMessenger(_))
                    {
                        right_clicked_messenger = Some(item.clone());
                    }
                    right_cursor = btn_rect.left() - 2.5 * s;
                }
                if let Some(item) = right_clicked_messenger {
                    self.execute_ignore_messenger(&item, out);
                } else if let Some(item) = clicked_notice {
                    if matches!(item.action, PawBagAction::OpenMessenger(_)) {
                        self.execute_bag_action(
                            item.action,
                            body.settings.paw_default_tab,
                            false,
                            close_now,
                            out,
                        );
                    } else {
                        self.collapse_to_notice(item.key);
                        out.animating = true;
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
        HeaderRightActionsResult {
            min_x: right_cursor,
            hovered_notice,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_header_left_identity(
        &mut self,
        ui: &mut egui::Ui,
        hdr_rect: Rect,
        cy: f32,
        s: f32,
        skin: &DesktopSkinPalette,
        inbox: bool,
        tab: PawTab,
        pending_count: usize,
        reduce_motion: bool,
        calendar_theme: Option<super::super::calendar_tab::CalendarPageTheme>,
        time_ink: Color32,
        time_width: f32,
        stamp_width: f32,
        stamp_right: f32,
        show_bell: bool,
        bell_width: f32,
        right_zone_min_x: f32,
        body: &PawPanelBodyData<'_>,
        style: &PawCushionStyle,
        is_top_fixed: bool,
        gesture_owns_click: bool,
        controls: &mut Vec<Rect>,
        out: &mut PawFrameOutput,
    ) -> HeaderLeftIdentityResult {
        let loc = active_locale(ui.ctx());
        let mut selected_tab: Option<PawTab> = None;
        let mut back_from_inbox = false;
        // ==================== 2. 左区（常驻百宝袋 3D 徽章 + 当前页面标题） ====================
        let orb_slot_sz = 20.0 * s;
        let orb_rect = Rect::from_min_size(
            Pos2::new(hdr_rect.left(), cy - orb_slot_sz * 0.5),
            Vec2::splat(orb_slot_sz),
        );
        let orb_resp = ui.interact(
            orb_rect.expand(1.5 * s),
            ui.id().with("peeko_hdr_paw_orb"),
            Sense::click(),
        );
        orb_resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                true,
                l_loc(loc, "百宝袋", "Paw Bag"),
            )
        });
        let orb_resp = orb_resp.on_hover_cursor(CursorIcon::PointingHand);
        let orb_hv = ui.ctx().animate_bool_with_time(
            Id::new("peeko_hdr_paw_orb_hv"),
            orb_resp.hovered(),
            if reduce_motion { 0.0 } else { 0.14 },
        );
        if (orb_hv - f32::from(u8::from(orb_resp.hovered()))).abs() > 0.005 {
            out.animating = true;
        }
        crate::ui::theme::paint_treasure_bag_cushion(
            ui.painter(),
            orb_rect.center(),
            19.5 * s,
            style,
            orb_hv,
            false,
            1.0,
            PawBagIcon::Paw,
            false,
        );
        let orb_hit_rect = orb_rect.expand(2.0 * s);
        let orb_pri_pressed = ui.input(|i| {
            i.pointer.primary_pressed()
                && i.pointer
                    .interact_pos()
                    .or_else(|| i.pointer.hover_pos())
                    .is_some_and(|p| orb_hit_rect.contains(p))
        });
        if orb_pri_pressed {
            self.note_paw_orb_press(true);
        }
        if !is_top_fixed {
            controls.push(orb_rect.expand(1.5 * s));
            if !gesture_owns_click && orb_resp.secondary_clicked() {
                self.show_context_menu = !self.show_context_menu;
            }
        }

        let content_left_x = orb_rect.right() + 5.5 * s;
        let mut title_x = content_left_x;
        let mut title_ink = skin.text_primary;
        let title = if inbox {
            let back_sz = 20.0 * s;
            let back_rect = Rect::from_min_size(
                Pos2::new(content_left_x, cy - back_sz * 0.5),
                Vec2::splat(back_sz),
            );
            let mut sub = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(back_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let btn = small_circle_btn(&mut sub, "←", s, l_loc(loc, "返回", "Back"));
            controls.push(back_rect.expand(2.0 * s));
            back_from_inbox = btn.clicked();
            title_x = back_rect.right() + 5.0 * s;
            if loc.is_english() {
                format!("Alerts ({pending_count})")
            } else {
                format!("待处理提醒 ({pending_count})")
            }
        } else if let Some(plugin) = self
            .active_plugin_id
            .as_deref()
            .and_then(|id| self.plugin_panels.iter().find(|panel| panel.plugin_id == id))
        {
            if !plugin.name.trim().is_empty() {
                plugin.name.clone()
            } else if !plugin.tree.title.trim().is_empty() {
                plugin.tree.title.clone()
            } else {
                plugin.plugin_id.clone()
            }
        } else {
            // 小工具二级页面在顶栏左侧渲染与通知收件箱一致的原生圆形「←」返回按钮，释放完整正文区空间
            if tab == PawTab::Toolbox
                && self.toolbox_state.subview != toolbox_tab::ToolboxSubview::Launcher
            {
                let back_sz = 20.0 * s;
                let back_rect = Rect::from_min_size(
                    Pos2::new(content_left_x, cy - back_sz * 0.5),
                    Vec2::splat(back_sz),
                );
                let mut sub = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(back_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                let btn = small_circle_btn(&mut sub, "←", s, l_loc(loc, "返回", "Back"));
                controls.push(back_rect.expand(2.0 * s));
                if btn.clicked() {
                    self.toolbox_state.step_back();
                }
                title_x = back_rect.right() + 5.0 * s;
            }
            let title = match tab {
                PawTab::Music => l_loc(loc, "音乐", "Music"),
                PawTab::Todo => l_loc(loc, "待办清单", "Todo"),
                PawTab::Water => l_loc(loc, "喝水提醒", "Water"),
                PawTab::Focus => l_loc(loc, "专注", "Focus"),
                PawTab::Sedentary => l_loc(loc, "久坐提醒", "Stretch"),
                PawTab::Weather if self.weather_solar_open => l_loc(loc, "日出日落", "Daylight"),
                PawTab::Weather => l_loc(loc, "天气", "Weather"),
                PawTab::Calendar => {
                    title_ink = time_ink;
                    if self.calendar_composer_open {
                        if super::super::calendar_tab::is_calendar_composer_editing(ui.ctx()) {
                            l_loc(loc, "编辑日程", "Edit Event")
                        } else {
                            l_loc(loc, "新建日程", "New Event")
                        }
                    } else {
                        l_loc(loc, "日程", "Calendar")
                    }
                }
                PawTab::Shelf => {
                    title_ink = shelf_page_theme(body.settings.desktop_skin, skin).primary;
                    l_loc(loc, "置物架", "Shelf")
                }
                PawTab::Clipboard => {
                    if ui.input(|input| !input.raw.hovered_files.is_empty()) {
                        selected_tab = Some(PawTab::Shelf);
                    }
                    title_ink = clipboard_page_theme(body.settings.desktop_skin, skin).primary;
                    l_loc(loc, "剪贴板", "Clipboard")
                }
                PawTab::Mail => crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::TabMail),
                PawTab::AiQuota => {
                    if super::super::ai_sessions_is_active(body.settings) {
                        crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::TabAiHub)
                    } else {
                        crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::TabAiQuota)
                    }
                }
                PawTab::Care => {
                    if loc.is_english() {
                        crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::TabCare)
                    } else {
                        "进宝养护"
                    }
                }
                PawTab::Wireless => crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::TabWireless),
                PawTab::Stock => match &self.stock_state.subview {
                    stock_tab::StockSubview::Home => {
                        crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::TabStock)
                    }
                    stock_tab::StockSubview::Add => l_loc(loc, "添加自选", "Add Symbol"),
                    stock_tab::StockSubview::Detail(_) => l_loc(loc, "个股详情", "Symbol Detail"),
                },
                PawTab::Perf => crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::TabPerf),
                PawTab::Toolbox => {
                    localize_toolbox_header_title(self.toolbox_state.header_title(), loc)
                }
            };
            title.to_owned()
        };

        let show_stock_status_pill = !inbox
            && self.active_plugin_id.is_none()
            && tab == PawTab::Stock
            && matches!(self.stock_state.subview, stock_tab::StockSubview::Home)
            && body.settings.stock_watch.enabled;
        let stock_status_pill = if show_stock_status_pill {
            let (status_label, is_warn) =
                stock_header_status_badge(self.stock_snapshot.as_deref(), loc);
            let pill_bg = if is_warn {
                mix_rgb(
                    skin.surface,
                    skin.caramel,
                    if skin.is_dark { 0.24 } else { 0.15 },
                )
            } else if skin.is_dark {
                skin.neutral_chip
            } else {
                skin.segmented_well
            };
            let pill_fg = if is_warn {
                ensure_contrast_over(skin.caramel, pill_bg, 4.5)
            } else {
                ensure_contrast_over(skin.text_secondary, pill_bg, 4.5)
            };
            let pill_galley = ui.painter().layout_no_wrap(
                status_label.to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                pill_fg,
            );
            let pill_w = pill_galley.size().x + 10.0 * s;
            let pill_gap = 5.5 * s;
            let title_nat_w = ui
                .painter()
                .layout_no_wrap(
                    title.clone(),
                    tfont(Surface::Panel, TypeRole::Title2, s),
                    title_ink,
                )
                .size()
                .x;
            Some((pill_galley, pill_bg, pill_fg, pill_w, pill_gap, title_nat_w))
        } else {
            None
        };

        let todo_progress_badge = if !inbox
            && self.active_plugin_id.is_none()
            && tab == PawTab::Todo
        {
            let today = body.now.date_naive();
            let today_str = today.to_string();
            let todo_total = body
                .daily
                .todos
                .iter()
                .filter(|t| t.scheduled_on(today))
                .count();
            if todo_total > 0 {
                let todo_done = body
                    .daily
                    .todos
                    .iter()
                    .filter(|t| t.scheduled_on(today) && t.is_done(&today_str))
                    .count();
                let fg = skin.text_muted;
                let progress_galley = ui.painter().layout_no_wrap(
                    format!(
                        "{} {todo_done}/{todo_total}",
                        l_loc(loc, "已完成", "Done")
                    ),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    fg,
                );
                let progress_w = progress_galley.size().x;
                let progress_gap = 8.0 * s;
                let title_nat_w = ui
                    .painter()
                    .layout_no_wrap(
                        title.clone(),
                        tfont(Surface::Panel, TypeRole::Title2, s),
                        title_ink,
                    )
                    .size()
                    .x;
                Some((progress_galley, fg, progress_w, progress_gap, title_nat_w))
            } else {
                None
            }
        } else {
            None
        };

        let show_ai_subtab_pill = !inbox
            && self.active_plugin_id.is_none()
            && tab == PawTab::AiQuota
            && super::super::ai_sessions_is_active(body.settings);
        let ai_subtab_pill = if show_ai_subtab_pill {
            let active_subtab = self.effective_ai_subtab(body.settings);
            let dot_col = self.ai_sessions_snapshot.as_deref().and_then(|snap| {
                if snap.blocked_count > 0 {
                    Some(skin.coral)
                } else if snap.active_count > 0 {
                    Some(skin.sage)
                } else {
                    None
                }
            });
            let sess_lbl = l_loc(loc, "会话", "Sessions");
            let quota_lbl = l_loc(loc, "额度", "Quota");
            let sess_text_w = ui
                .painter()
                .layout_no_wrap(
                    sess_lbl.to_owned(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_primary,
                )
                .size()
                .x;
            let quota_text_w = ui
                .painter()
                .layout_no_wrap(
                    quota_lbl.to_owned(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_primary,
                )
                .size()
                .x;
            let dot_extra = if dot_col.is_some() { 6.5 * s } else { 0.0 };
            let seg_pad = 5.5 * s;
            let sess_seg_w = sess_text_w + seg_pad * 2.0 + dot_extra;
            let quota_seg_w = quota_text_w + seg_pad * 2.0;
            let inner_pad = 2.0 * s;
            let seg_gap = 1.5 * s;
            let pill_w = inner_pad * 2.0 + sess_seg_w + seg_gap + quota_seg_w;
            let pill_gap = 6.0 * s;
            let title_nat_w = ui
                .painter()
                .layout_no_wrap(
                    title.clone(),
                    tfont(Surface::Panel, TypeRole::Title2, s),
                    title_ink,
                )
                .size()
                .x;
            Some((
                active_subtab,
                dot_col,
                sess_seg_w,
                quota_seg_w,
                inner_pad,
                seg_gap,
                pill_w,
                pill_gap,
                title_nat_w,
            ))
        } else {
            None
        };

        // 日期与时钟是一组。提醒铃铛出现时只占组左侧的位置。
        let gap = 6.0 * s;
        let available_right = right_zone_min_x - gap;
        let calendar_composer_active = calendar_theme.is_some() && self.calendar_composer_open;
        let stock_pill_reserve = stock_status_pill
            .as_ref()
            .map_or(0.0, |(_, _, _, pill_w, pill_gap, _)| *pill_gap + *pill_w);
        let todo_progress_reserve = todo_progress_badge
            .as_ref()
            .map_or(0.0, |(_, _, progress_w, progress_gap, _)| {
                *progress_gap + *progress_w
            });
        let ai_subtab_reserve = ai_subtab_pill
            .as_ref()
            .map_or(0.0, |(_, _, _, _, _, _, pill_w, pill_gap, _)| {
                *pill_gap + *pill_w
            });
        let inline_badge_reserve = stock_pill_reserve + todo_progress_reserve + ai_subtab_reserve;
        let title_min_width = if let Some((_, _, _, _, _, title_nat_w)) = &stock_status_pill {
            *title_nat_w + stock_pill_reserve + 6.0 * s
        } else if let Some((_, _, _, _, _, _, _, _, title_nat_w)) = &ai_subtab_pill {
            *title_nat_w + ai_subtab_reserve + 4.0 * s
        } else if let Some((_, _, _, _, title_nat_w)) = &todo_progress_badge {
            *title_nat_w + todo_progress_reserve + 4.0 * s
        } else if calendar_composer_active {
            66.0 * s
        } else {
            38.0 * s
        };
        let available_left = title_x + title_min_width + gap;
        let full_width = bell_width + stamp_width;
        let compact_width = bell_width + time_width;
        let draw_date = available_right - available_left >= full_width;
        let draw_time = draw_date || available_right - available_left >= compact_width;
        let draw_bell = show_bell && (draw_time || available_right - available_left >= 16.0 * s);
        let group_width = match (draw_date, draw_time, draw_bell) {
            (true, _, _) => full_width,
            (false, true, _) => compact_width,
            (false, false, true) => 16.0 * s,
            _ => 0.0,
        };
        let group_x = if group_width > 0.0 {
            let ideal_x = if draw_time {
                stamp_right - group_width
            } else {
                hdr_rect.center().x - group_width * 0.5
            };
            ideal_x.clamp(available_left, (available_right - group_width).max(available_left))
        } else {
            right_zone_min_x
        };
        let title_width = (group_x - gap - title_x - inline_badge_reserve).max(1.0);
        let mut title_job = egui::text::LayoutJob::simple(
            title,
            tfont(Surface::Panel, TypeRole::Title2, s),
            title_ink,
            title_width,
        );
        title_job.wrap.max_rows = 1;
        title_job.wrap.break_anywhere = true;
        let title = ui.painter().layout_job(title_job);
        let title_rendered_w = title.size().x;
        let title_h = title.size().y;
        let title_baseline = galley_baseline_y(&title);
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(title_x, cy - title_h * 0.5),
            title,
            title_ink,
        );

        if let Some((
            active_subtab,
            dot_col,
            sess_seg_w,
            quota_seg_w,
            inner_pad,
            seg_gap,
            pill_w,
            pill_gap,
            _,
        )) = ai_subtab_pill
        {
            let pill_h = 18.0 * s;
            let pill_x = title_x + title_rendered_w + pill_gap;
            let pill_rect = Rect::from_min_size(
                Pos2::new(pill_x, cy - pill_h * 0.5),
                Vec2::new(pill_w, pill_h),
            );
            let max_pill_right = if draw_time {
                group_x - 3.0 * s
            } else {
                right_zone_min_x - 2.0 * s
            };
            if pill_rect.right() <= max_pill_right {
                let well_bg = Color32::from_rgb(
                    skin.segmented_well.r(),
                    skin.segmented_well.g(),
                    skin.segmented_well.b(),
                );
                let border_src = Color32::from_rgb(
                    skin.stage_border.r(),
                    skin.stage_border.g(),
                    skin.stage_border.b(),
                );
                let well_bd = mix_rgb(well_bg, border_src, 0.90);
                let stroke_w = (1.0 * s).max(1.0);
                if ui.is_rect_visible(pill_rect) {
                    ui.painter().rect_filled(pill_rect, pill_h * 0.5, well_bg);
                    ui.painter().rect_stroke(
                        pill_rect,
                        pill_h * 0.5,
                        Stroke::new(stroke_w, well_bd),
                        StrokeKind::Inside,
                    );
                }

                let seg_h = pill_h - 3.0 * s;
                let seg_y = cy - seg_h * 0.5;
                let sess_rect = Rect::from_min_size(
                    Pos2::new(pill_rect.left() + inner_pad, seg_y),
                    Vec2::new(sess_seg_w, seg_h),
                );
                let quota_rect = Rect::from_min_size(
                    Pos2::new(sess_rect.right() + seg_gap, seg_y),
                    Vec2::new(quota_seg_w, seg_h),
                );

                let sel_bg = Color32::from_rgb(
                    skin.selected_pill.r(),
                    skin.selected_pill.g(),
                    skin.selected_pill.b(),
                );
                let sel_bd = if skin.selected_pill_border.a() > 0 {
                    Some(mix_rgb(
                        sel_bg,
                        Color32::from_rgb(
                            skin.selected_pill_border.r(),
                            skin.selected_pill_border.g(),
                            skin.selected_pill_border.b(),
                        ),
                        f32::from(skin.selected_pill_border.a()) / 255.0,
                    ))
                } else {
                    None
                };

                let mut next_subtab: Option<AiSubTab> = None;
                for (subtab, seg_rect, label, id_salt, opt_dot) in [
                    (
                        AiSubTab::Sessions,
                        sess_rect,
                        l_loc(loc, "会话", "Sessions"),
                        "peeko_hdr_ai_subtab_sessions",
                        dot_col,
                    ),
                    (
                        AiSubTab::Quota,
                        quota_rect,
                        l_loc(loc, "额度", "Quota"),
                        "peeko_hdr_ai_subtab_quota",
                        None,
                    ),
                ] {
                    let is_sel = active_subtab == subtab;
                    let resp = ui
                        .interact(seg_rect, ui.id().with(id_salt), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            true,
                            is_sel,
                            label,
                        )
                    });
                    if ui.is_rect_visible(seg_rect) {
                        let seg_r = seg_h * 0.5;
                        let bg_for_contrast = if is_sel {
                            ui.painter().rect_filled(seg_rect, seg_r, sel_bg);
                            if let Some(bd) = sel_bd {
                                ui.painter().rect_stroke(
                                    seg_rect,
                                    seg_r,
                                    Stroke::new(stroke_w, bd),
                                    StrokeKind::Inside,
                                );
                            }
                            sel_bg
                        } else {
                            if resp.hovered() || resp.has_focus() {
                                ui.painter().rect_filled(
                                    seg_rect,
                                    seg_r,
                                    crate::ui::theme::linear_premul(skin.text_primary, 0.08),
                                );
                            }
                            well_bg
                        };
                        let fg = ensure_contrast_over(
                            if is_sel || resp.hovered() {
                                skin.text_primary
                            } else {
                                skin.text_secondary
                            },
                            bg_for_contrast,
                            4.5,
                        );
                        let g = ui.painter().layout_no_wrap(
                            label.to_owned(),
                            tfont(Surface::Panel, TypeRole::Caption, s),
                            fg,
                        );
                        if let Some(raw_dot) = opt_dot {
                            let dot_r = 2.0 * s;
                            let dot_gap = 2.5 * s;
                            let group_w = dot_r * 2.0 + dot_gap + g.size().x;
                            let gx = seg_rect.center().x - group_w * 0.5;
                            let dot_c = Pos2::new(gx + dot_r, seg_rect.center().y);
                            let dot_checked =
                                ensure_contrast_over(raw_dot, bg_for_contrast, 3.0);
                            ui.painter().circle_filled(dot_c, dot_r, dot_checked);
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(
                                    gx + dot_r * 2.0 + dot_gap,
                                    seg_rect.center().y - g.mesh_bounds.center().y,
                                ),
                                g,
                                fg,
                            );
                        } else {
                            paint_crisp_galley(
                                ui.painter(),
                                seg_rect.center() - g.mesh_bounds.center().to_vec2(),
                                g,
                                fg,
                            );
                        }
                    }
                    if !gesture_owns_click && resp.clicked() {
                        next_subtab = Some(subtab);
                    }
                }

                if let Some(chosen) = next_subtab {
                    self.ai_subtab = chosen;
                    self.ai_subtab_user_chosen = true;
                    self.invalidate_tab_measured_height(PawTab::AiQuota);
                    out.animating = true;
                }
                controls.push(pill_rect.expand(1.5 * s));
            }
        }

        if let Some((progress_galley, progress_fg, progress_w, progress_gap, _)) =
            todo_progress_badge
        {
            let progress_x = title_x + title_rendered_w + progress_gap;
            let max_progress_right = if draw_time {
                group_x - 4.0 * s
            } else {
                right_zone_min_x - 2.0 * s
            };
            if progress_x + progress_w <= max_progress_right {
                let progress_y =
                    (cy - title_h * 0.5) + title_baseline - galley_baseline_y(&progress_galley);
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(progress_x, progress_y),
                    progress_galley,
                    progress_fg,
                );
            }
        }

        if let Some((pill_galley, pill_bg, pill_fg, pill_w, pill_gap, _)) = stock_status_pill {
            let pill_h = 18.0 * s;
            let pill_x = title_x + title_rendered_w + pill_gap;
            let pill_rect = Rect::from_min_size(
                Pos2::new(pill_x, cy - pill_h * 0.5),
                Vec2::new(pill_w, pill_h),
            );
            let max_pill_right = if draw_time {
                group_x - 3.0 * s
            } else {
                right_zone_min_x - 2.0 * s
            };
            if pill_rect.right() <= max_pill_right && ui.is_rect_visible(pill_rect) {
                ui.painter().rect_filled(pill_rect, pill_h * 0.5, pill_bg);
                paint_crisp_galley(
                    ui.painter(),
                    pill_rect.center() - pill_galley.mesh_bounds.center().to_vec2(),
                    pill_galley,
                    pill_fg,
                );
                if draw_time && group_x - pill_rect.right() >= 8.0 * s {
                    let ppp = ui.ctx().pixels_per_point().max(0.5);
                    let raw_sep_x = (pill_rect.right() + group_x) * 0.5;
                    let sep_x = (raw_sep_x * ppp).round() / ppp;
                    let sep_half_h = 5.5 * s;
                    let sep_col = mix_rgb(skin.surface, skin.text_muted, 0.34);
                    ui.painter().line_segment(
                        [
                            Pos2::new(sep_x, cy - sep_half_h),
                            Pos2::new(sep_x, cy + sep_half_h),
                        ],
                        Stroke::new((1.0 * s).max(1.0), sep_col),
                    );
                }
            }
        }

        if let Some(cal_theme) = calendar_theme.filter(|_| !self.calendar_composer_open) {
            let label = l_loc(loc, "＋ 新增", "+ New");
            let fg = cal_theme.add_ink;
            let text = ui.painter().layout_no_wrap(
                label.to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                fg,
            );
            let pill_h = 20.5 * s;
            let pill_x = title_x + title_rendered_w + 8.0 * s;
            let max_pill_w = (group_x - 4.0 * s - pill_x).max(text.size().x + 6.0 * s);
            let pill_w = (text.size().x + 12.0 * s).min(max_pill_w);
            let pill_rect = Rect::from_min_size(
                Pos2::new(pill_x, cy - pill_h * 0.5),
                Vec2::new(pill_w, pill_h),
            );
            let resp = ui
                .interact(
                    pill_rect,
                    ui.id().with("peeko_hdr_cal_add"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label)
            });
            if ui.is_rect_visible(pill_rect) {
                let hovered = resp.hovered() || resp.has_focus();
                let fill = if hovered {
                    cal_theme.add_hover
                } else {
                    cal_theme.add_fill
                };
                ui.painter().rect_filled(pill_rect, pill_h * 0.5, fill);
                paint_crisp_galley(
                    ui.painter(),
                    pill_rect.center() - text.mesh_bounds.center().to_vec2(),
                    text,
                    fg,
                );
            }
            if resp.clicked() && !gesture_owns_click {
                self.toggle_calendar_composer(ui.ctx(), body.now, body.settings, out);
            }
            controls.push(pill_rect.expand(1.5 * s));
        }
        HeaderLeftIdentityResult {
            orb_rect,
            back_from_inbox,
            selected_tab,
            draw_date,
            draw_time,
            draw_bell,
            group_x,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_header_center_stamp(
        &self,
        ui: &mut egui::Ui,
        cy: f32,
        s: f32,
        skin: &DesktopSkinPalette,
        group_x: f32,
        draw_bell: bool,
        bell_width: f32,
        draw_time: bool,
        draw_date: bool,
        date: std::sync::Arc<egui::Galley>,
        time: std::sync::Arc<egui::Galley>,
        date_gap: f32,
        date_ink: Color32,
        time_ink: Color32,
        controls: &mut Vec<Rect>,
    ) -> bool {
        let mut open_inbox = false;
        let mut cur_x = group_x;
        if draw_bell {
            let bell_rect = Rect::from_min_size(
                Pos2::new(cur_x, cy - 8.0 * s),
                Vec2::splat(16.0 * s),
            );
            let bell_resp = ui
                .interact(
                    bell_rect.expand(2.5 * s),
                    ui.id().with("peeko_hdr_center_bell"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            bell_resp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    l(ui.ctx(), "待处理提醒", "Pending alerts"),
                )
            });
            if bell_resp.hovered() {
                ui.painter().circle_filled(bell_rect.center(), 8.5 * s, skin.hover_fill);
            }
            let bell_fg = if bell_resp.hovered() { skin.text_primary } else { skin.text_secondary };
            let swing = damped_bell_swing(self.bell_swing_elapsed);
            paint_swinging_bell(
                ui.painter(), bell_rect.center(), 11.2 * s, bell_fg, swing, true,
            );
            open_inbox = bell_resp.clicked();
            controls.push(bell_rect.expand(2.5 * s));
            cur_x += bell_width;
        }
        if draw_time {
            let ppp = ui.ctx().pixels_per_point().max(0.5);
            let baseline = header_stamp_baseline(cy, draw_date.then_some(date.as_ref()), &time);
            let baseline = (baseline * ppp).round() / ppp;
            if draw_date {
                let date_width = date.size().x;
                paint_header_stamp(ui.painter(), cur_x, baseline, date, date_ink);
                cur_x += date_width + date_gap;
            }
            paint_header_stamp(ui.painter(), cur_x, baseline, time, time_ink);
        }
        open_inbox
    }
}
