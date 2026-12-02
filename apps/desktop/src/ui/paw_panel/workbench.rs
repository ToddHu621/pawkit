//! 百宝袋展开态的页标题、日期时间与页面操作，
//! 两侧圆形翻页箭头与底部弹簧居中页码豆。

use super::clipboard_tab::clipboard_page_theme;
use super::shelf_tab::shelf_page_theme;
use super::tab_helpers::galley_baseline_y;
use super::*;
use crate::ui::island_paint::paint_chevron_btn;
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::tfont_w;
use chrono::Datelike;
use std::f32::consts::TAU;

/// 灵动岛展开态的独立分页，对应底部一颗页码豆。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisualPage {
    pub representative: PawTab,
}

impl VisualPage {
    pub fn contains(&self, tab: PawTab) -> bool {
        self.representative == tab
    }

    pub fn label(&self) -> &'static str {
        match self.representative {
            PawTab::Water => "喝水",
            PawTab::Shelf => "置物架",
            tab => tab.label(),
        }
    }
}

/// 每个启用页签对应一个分页。提醒或其他入口也可以临时打开未启用的页签。
pub fn build_visual_pages(
    tabs: &[PawTab],
    temp_tab: Option<PawTab>,
    active_tab: PawTab,
) -> Vec<VisualPage> {
    visual_pages_for(tabs, temp_tab, active_tab)
        .into_iter()
        .map(|representative| VisualPage { representative })
        .collect()
}

pub fn visual_pages_for(
    tabs: &[PawTab],
    temp_tab: Option<PawTab>,
    active_tab: PawTab,
) -> Vec<PawTab> {
    let mut pages = Vec::with_capacity(tabs.len() + usize::from(temp_tab.is_some()));
    for tab in tabs.iter().copied().chain(temp_tab) {
        if !pages.contains(&tab) {
            pages.push(tab);
        }
    }
    if pages.is_empty() {
        pages.push(active_tab);
    }
    pages
}

pub fn step_visual_page(
    tabs: &[PawTab],
    temp_tab: Option<PawTab>,
    active_tab: PawTab,
    forward: bool,
) -> PawTab {
    let pages = visual_pages_for(tabs, temp_tab, active_tab);
    if pages.len() <= 1 {
        return active_tab;
    }
    let cur_idx = pages.iter().position(|&tab| tab == active_tab).unwrap_or(0);
    let next_idx = if forward {
        (cur_idx + 1) % pages.len()
    } else {
        (cur_idx + pages.len() - 1) % pages.len()
    };
    pages[next_idx]
}

/// 绘制平滑 8 齿渐开线斜切轮廓齿轮 + 清晰中心轴孔（简洁工业轮廓，告别带刺放射线）。
pub(crate) fn paint_header_gear_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let r_tip = size * 0.455;
    let r_root = size * 0.345;
    let r_bore = size * 0.155;
    let sw = (size * 0.088).clamp(0.95, 1.28);
    let teeth = 8usize;
    let step = TAU / teeth as f32;
    let mut contour = Vec::with_capacity(teeth * 6);
    for i in 0..teeth {
        let base = i as f32 * step;
        for &(da, rad) in &[
            (-0.27_f32, r_root),
            (-0.185, r_root),
            (-0.115, r_tip),
            (0.115, r_tip),
            (0.185, r_root),
            (0.27, r_root),
        ] {
            let a = base + da;
            contour.push(center + Vec2::new(rad * a.cos(), rad * a.sin()));
        }
    }
    painter.add(egui::Shape::closed_line(contour, Stroke::new(sw, color)));
    painter.circle_stroke(center, r_bore, Stroke::new((sw * 0.96).max(0.92), color));
}

fn header_gear_at(
    ui: &mut egui::Ui,
    rect: Rect,
    s: f32,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let resp = ui.interact(rect, ui.id().with("peeko_hdr_gear_btn"), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "设置")
    });
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let k = if pressed { 0.90 } else { 1.0 };
        let sk = s * k;
        let c = rect.center();
        if hovered || pressed {
            if skin.is_liquid_glass {
                let orb_r = Rect::from_center_size(c, Vec2::splat(19.0 * sk));
                crate::ui::theme::paint_ios26_glass_droplet(
                    ui.painter(),
                    orb_r,
                    orb_r.height() * 0.5,
                    if hovered { 1.0 } else { 0.0 },
                    if pressed { 1.0 } else { 0.0 },
                    false,
                    1.0,
                    s,
                );
            } else if hovered {
                ui.painter().circle_filled(c, 9.5 * sk, skin.hover_fill);
            }
        }
        let fg = if hovered {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        paint_header_gear_icon(ui.painter(), c, 11.6 * sk, fg);
        // 保留透明布局节点以兼容无头测试按符号定位按钮
        let g = ui.painter().layout_no_wrap(
            "⚙".to_string(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            Color32::TRANSPARENT,
        );
        paint_crisp_galley(
            ui.painter(),
            c - g.mesh_bounds.center().to_vec2(),
            g,
            Color32::TRANSPARENT,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[allow(dead_code)]
pub(super) fn header_gear_circle_btn(ui: &mut egui::Ui, s: f32) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0 * s), Sense::hover());
    header_gear_at(ui, rect, s, &active_desktop_skin(ui.ctx()))
}

const TOOLBOX_HEADER_BLUE: Color32 = Color32::from_rgb(0x00, 0x7A, 0xFF);

/// 绘制迷你矢量拼图块图标（顶凸圆榫 + 右凸圆榫 + 左内凹卯口，光学居中 `[-0.415, +0.415] * size`）。
fn paint_header_puzzle_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let sw = (size * 0.105).clamp(1.0, 1.35);
    let at = |x: f32, y: f32| center + Vec2::new(x - 0.025, y + 0.025) * size;
    let push_arc = |pts: &mut Vec<Pos2>, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, steps: usize| {
        for i in 0..=steps {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            pts.push(at(cx + r * a.cos(), cy + r * a.sin()));
        }
    };

    let bx0 = -0.39_f32;
    let bx1 = 0.19_f32;
    let by0 = -0.19_f32;
    let by1 = 0.39_f32;
    let mx = (bx0 + bx1) * 0.5;
    let my = (by0 + by1) * 0.5;
    let cr = 0.08_f32;

    let tab_off = 0.115_f32;
    let tab_r = 0.135_f32;
    let tab_dx = (tab_r * tab_r - tab_off * tab_off).sqrt();

    let sock_off = 0.06_f32;
    let sock_r = 0.115_f32;
    let sock_dy = (sock_r * sock_r - sock_off * sock_off).sqrt();

    let mut pts = Vec::with_capacity(64);
    // 1. 顶边左段 -> 顶凸圆榫（顺时针过正上方）
    let top_a0 = tab_off.atan2(-tab_dx);
    let top_a1 = tab_off.atan2(tab_dx) + TAU;
    push_arc(&mut pts, mx, by0 - tab_off, tab_r, top_a0, top_a1, 12);
    // 2. 右上圆角
    push_arc(
        &mut pts,
        bx1 - cr,
        by0 + cr,
        cr,
        -std::f32::consts::FRAC_PI_2,
        0.0,
        4,
    );
    // 3. 右凸圆榫（顺时针过正右方）
    let right_a0 = (-tab_dx).atan2(-tab_off);
    let right_a1 = tab_dx.atan2(-tab_off);
    push_arc(&mut pts, bx1 + tab_off, my, tab_r, right_a0, right_a1, 12);
    // 4. 右下圆角
    push_arc(
        &mut pts,
        bx1 - cr,
        by1 - cr,
        cr,
        0.0,
        std::f32::consts::FRAC_PI_2,
        4,
    );
    // 5. 左下圆角
    push_arc(
        &mut pts,
        bx0 + cr,
        by1 - cr,
        cr,
        std::f32::consts::FRAC_PI_2,
        std::f32::consts::PI,
        4,
    );
    // 6. 左内凹卯口（逆时针向内弧入）
    let sock_a0 = sock_dy.atan2(-sock_off);
    let sock_a1 = (-sock_dy).atan2(-sock_off);
    push_arc(&mut pts, bx0 + sock_off, my, sock_r, sock_a0, sock_a1, 10);
    // 7. 左上圆角
    push_arc(
        &mut pts,
        bx0 + cr,
        by0 + cr,
        cr,
        std::f32::consts::PI,
        1.5 * std::f32::consts::PI,
        4,
    );

    painter.add(egui::Shape::closed_line(pts, Stroke::new(sw, color)));
}

fn toolbox_plugin_manager_button(
    ui: &mut egui::Ui,
    right_x: &mut f32,
    center_y: f32,
    scale: f32,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let label = "插件管理";
    let base_ink = skin.workbench_accent(TOOLBOX_HEADER_BLUE);
    let text = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, scale),
        base_ink,
    );
    let icon_sz = 12.0 * scale;
    let pad_l = 4.0 * scale;
    let icon_gap = 3.0 * scale;
    let pad_r = 4.5 * scale;
    let size = Vec2::new(
        pad_l + icon_sz + icon_gap + text.size().x + pad_r,
        19.5 * scale,
    );
    let rect = Rect::from_min_size(
        Pos2::new(*right_x - size.x, center_y - size.y * 0.5),
        size,
    );
    *right_x = rect.left() - 3.5 * scale;

    let response = ui
        .interact(rect, ui.id().with("hdr_tb_plugin_manager"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let highlighted = response.hovered() || response.has_focus();
        let pressed = response.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.35 * scale) } else { rect };
        let r = draw_r.height() * 0.5;
        if highlighted || pressed {
            if skin.is_liquid_glass {
                crate::ui::theme::paint_ios26_glass_droplet(
                    ui.painter(),
                    draw_r,
                    r,
                    if highlighted { 1.0 } else { 0.0 },
                    if pressed { 1.0 } else { 0.0 },
                    false,
                    1.0,
                    scale,
                );
            } else if highlighted {
                ui.painter().rect_filled(draw_r, r, skin.hover_fill);
            }
        }
        let ink = if highlighted && !skin.is_liquid_glass {
            ensure_contrast_over(base_ink, skin.hover_fill, 4.5)
        } else {
            base_ink
        };
        let icon_center = Pos2::new(draw_r.left() + pad_l + icon_sz * 0.5, center_y);
        paint_header_puzzle_icon(ui.painter(), icon_center, icon_sz, ink);
        let text_left = Pos2::new(
            draw_r.left() + pad_l + icon_sz + icon_gap - text.mesh_bounds.left(),
            center_y - text.mesh_bounds.center().y,
        );
        paint_crisp_galley(ui.painter(), text_left, text, ink);
    }
    response
}

#[allow(clippy::too_many_arguments)]
fn header_action_pill_right(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    right_x: &mut f32,
    cy: f32,
    label: &str,
    min_label_for_width: Option<&str>,
    confirm_danger: bool,
    s: f32,
) -> egui::Response {
    header_action_pill_right_inner(
        ui,
        id_salt,
        right_x,
        cy,
        label,
        min_label_for_width,
        false,
        None,
        confirm_danger,
        s,
    )
}

#[allow(clippy::too_many_arguments)]
fn header_action_pill_right_inner(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    right_x: &mut f32,
    cy: f32,
    label: &str,
    min_label_for_width: Option<&str>,
    selected: bool,
    selected_accent: Option<Color32>,
    confirm_danger: bool,
    s: f32,
) -> egui::Response {
    let skin = active_desktop_skin(ui.ctx());
    let font = tfont(Surface::Panel, TypeRole::Caption, s);
    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), skin.text_primary);
    let min_w = min_label_for_width.map_or(0.0, |ref_lbl| {
        ui.painter()
            .layout_no_wrap(ref_lbl.to_owned(), font, skin.text_primary)
            .size()
            .x
    });
    let text_w = g.size().x.max(min_w);
    let w = text_w + 11.0 * s;
    let h = 19.5 * s;
    let rect = Rect::from_min_size(Pos2::new(*right_x - w, cy - h * 0.5), Vec2::new(w, h));
    *right_x = rect.left() - 3.5 * s;

    let resp = ui
        .interact(rect, ui.id().with(id_salt), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.4 * s) } else { rect };
        let r = draw_r.height() * 0.5;
        let fg = if confirm_danger {
            let bg = if skin.is_dark {
                if resp.hovered() {
                    Color32::from_rgb(132, 34, 42)
                } else {
                    Color32::from_rgb(106, 28, 36)
                }
            } else if resp.hovered() {
                mix_rgb(skin.coral_soft, skin.coral, 0.22)
            } else {
                skin.coral_soft
            };
            ui.painter().rect_filled(draw_r, r, bg);
            if skin.is_dark {
                Color32::WHITE
            } else {
                skin.workbench_accent(skin.coral)
            }
        } else if let Some(raw_accent) = selected.then_some(selected_accent).flatten() {
            let accent = skin.workbench_accent(raw_accent);
            if skin.is_liquid_glass {
                crate::ui::theme::paint_ios26_glass_droplet(
                    ui.painter(),
                    draw_r,
                    r,
                    if resp.hovered() { 1.0 } else { 0.0 },
                    if pressed { 1.0 } else { 0.0 },
                    true,
                    1.0,
                    s,
                );
                accent
            } else {
                let bg = mix_rgb(
                    skin.surface,
                    accent,
                    if skin.is_dark {
                        if resp.hovered() { 0.30 } else { 0.22 }
                    } else if resp.hovered() {
                        0.22
                    } else {
                        0.14
                    },
                );
                ui.painter().rect_filled(draw_r, r, bg);
                ensure_contrast_over(accent, bg, 4.5)
            }
        } else {
            if selected || resp.hovered() || pressed {
                if skin.is_liquid_glass {
                    crate::ui::theme::paint_ios26_glass_droplet(
                        ui.painter(),
                        draw_r,
                        r,
                        if resp.hovered() { 1.0 } else { 0.0 },
                        if pressed { 1.0 } else { 0.0 },
                        selected,
                        1.0,
                        s,
                    );
                } else if selected {
                    ui.painter().rect_filled(draw_r, r, skin.selected_pill);
                } else if resp.hovered() {
                    ui.painter().rect_filled(draw_r, r, skin.hover_fill);
                }
            }
            if selected || resp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            }
        };
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp
}

fn weather_refresh_button(
    ui: &mut egui::Ui,
    right_x: &mut f32,
    center_y: f32,
    scale: f32,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let label = "刷新";
    let text = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, scale),
        skin.text_secondary,
    );
    let size = Vec2::new(text.size().x + 22.0 * scale, 19.5 * scale);
    let rect = Rect::from_min_size(
        Pos2::new(*right_x - size.x, center_y - size.y * 0.5),
        size,
    );
    *right_x = rect.left() - 3.5 * scale;
    let response = ui
        .interact(rect, ui.id().with("hdr_weather_refresh"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let highlighted = response.hovered() || response.has_focus();
        let pressed = response.is_pointer_button_down_on();
        let ink = if highlighted { skin.text_primary } else { skin.text_secondary };
        if highlighted || pressed {
            if skin.is_liquid_glass {
                crate::ui::theme::paint_ios26_glass_droplet(
                    ui.painter(),
                    if pressed { rect.shrink(0.35 * scale) } else { rect },
                    rect.height() * 0.5,
                    if highlighted { 1.0 } else { 0.0 },
                    if pressed { 1.0 } else { 0.0 },
                    false,
                    1.0,
                    scale,
                );
            } else if highlighted {
                ui.painter().rect_filled(rect, rect.height() * 0.5, skin.hover_fill);
            }
        }
        crate::ui::island_paint::paint_reset_spin(
            ui.painter(),
            Pos2::new(rect.left() + 8.0 * scale, center_y),
            0.0,
            ink,
            0.52 * scale,
        );
        let baseline_left = Pos2::new(rect.left() + 16.0 * scale, center_y)
            - Vec2::new(text.mesh_bounds.left(), text.mesh_bounds.center().y);
        paint_crisp_galley(ui.painter(), baseline_left, text, ink);
    }
    response
}

pub(super) struct WorkbenchHeaderZones {
    pub controls: Vec<Rect>,
    #[allow(dead_code)]
    pub paw_orb: Rect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WorkbenchPageSlot {
    Builtin(PawTab),
    Plugin { id: String, name: String },
}

impl WorkbenchPageSlot {
    fn label(&self) -> &str {
        match self {
            Self::Builtin(tab) => VisualPage {
                representative: *tab,
            }
            .label(),
            Self::Plugin { name, id } => {
                if name.trim().is_empty() {
                    id.as_str()
                } else {
                    name.as_str()
                }
            }
        }
    }
}

fn workbench_settings_command(tab: PawTab, plugin_id: Option<&str>, inbox: bool) -> StageCommand {
    if inbox {
        return StageCommand::OpenSettingsSection(SettingsSection::ReminderRouting);
    }
    if let Some(plugin_id) = plugin_id {
        return StageCommand::OpenPluginSettings(plugin_id.to_owned());
    }
    StageCommand::OpenSettingsSection(match tab {
        PawTab::Music => SettingsSection::Lyrics,
        PawTab::Todo => SettingsSection::Todos,
        PawTab::Water => SettingsSection::Hydration,
        PawTab::Focus => SettingsSection::FocusTimer,
        PawTab::Sedentary => SettingsSection::Sedentary,
        PawTab::Weather => SettingsSection::Weather,
        PawTab::Calendar => SettingsSection::Calendar,
        PawTab::Shelf => SettingsSection::Shelf,
        PawTab::Clipboard => SettingsSection::Clipboard,
        PawTab::Mail => SettingsSection::Mail,
        PawTab::AiQuota => SettingsSection::AiQuota,
        PawTab::Care => SettingsSection::PetCare,
        PawTab::Wireless => SettingsSection::Wireless,
        PawTab::Stock => SettingsSection::StockWatch,
        PawTab::Toolbox => SettingsSection::Plugins,
    })
}

fn stock_header_status_badge(
    snap: Option<&crate::assist::stock_watch::StockStateSnapshot>,
) -> (&'static str, bool) {
    use crate::assist::stock_watch::{DataFreshness, TradingSession};
    let Some(snap) = snap else {
        return ("休市", false);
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
        return ("连接异常", true);
    }
    let has_stale = snap
        .quotes
        .values()
        .any(|q| q.freshness == DataFreshness::Stale);
    if has_stale {
        return ("缓存", true);
    }
    match snap.session {
        TradingSession::PreMarket => ("盘前", false),
        TradingSession::Morning | TradingSession::Afternoon => ("交易中", false),
        TradingSession::MiddayBreak => ("午休", false),
        TradingSession::Closed
        | TradingSession::Weekend
        | TradingSession::Holiday
        | TradingSession::Unknown => ("休市", false),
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

impl PawPanelState {
    pub(super) fn effective_ai_subtab(&self, settings: &Settings) -> AiSubTab {
        if !super::ai_sessions_is_active(settings) {
            return AiSubTab::Quota;
        }
        if !self.ai_subtab_user_chosen
            && (!super::ai_quota_is_active(settings) || settings.ai_quota.accounts.is_empty())
        {
            return AiSubTab::Sessions;
        }
        self.ai_subtab
    }

    pub(super) fn workbench_page_slots(&self, enabled_tabs: &[PawTab]) -> Vec<WorkbenchPageSlot> {
        let temp_for_vp = self
            .temp_unlisted_tab
            .or_else(|| self.opened_from_strip.then_some(PawTab::Music));
        let visual_pages = build_visual_pages(enabled_tabs, temp_for_vp, self.active_tab);
        let mut slots = Vec::with_capacity(visual_pages.len() + self.plugin_panels.len());
        for vp in visual_pages {
            slots.push(WorkbenchPageSlot::Builtin(vp.representative));
        }
        for snap in &self.plugin_panels {
            slots.push(WorkbenchPageSlot::Plugin {
                id: snap.plugin_id.clone(),
                name: snap.name.clone(),
            });
        }
        slots
    }

    pub(super) fn active_workbench_slot_index(&self, slots: &[WorkbenchPageSlot]) -> usize {
        if let Some(plugin_id) = self.active_plugin_id.as_deref() {
            if let Some(idx) = slots.iter().position(|slot| {
                matches!(slot, WorkbenchPageSlot::Plugin { id, .. } if id == plugin_id)
            }) {
                return idx;
            }
        }
        slots
            .iter()
            .position(|slot| matches!(slot, WorkbenchPageSlot::Builtin(tab) if *tab == self.active_tab))
            .unwrap_or(0)
    }

    pub(super) fn select_plugin_panel(&mut self, plugin_id: String, out: &mut PawFrameOutput) {
        if self.active_plugin_id.as_deref() != Some(plugin_id.as_str()) {
            self.active_plugin_id = Some(plugin_id);
            self.clipboard_tab.reset_interaction();
            self.shelf_tab.close_menu();
            self.todo_time_open = false;
            self.todo_templates_open = false;
            self.measured_tab_panel_h = None;
            self.refresh_panel_size_hint_for_active_page();
            out.animating = true;
        }
    }

    pub(super) fn switch_tab(
        &mut self,
        tab: PawTab,
        enabled_tabs: &[PawTab],
        out: &mut PawFrameOutput,
    ) {
        self.select_workbench_tab(tab, out);
        if !enabled_tabs.contains(&tab) {
            self.temp_unlisted_tab = Some(tab);
        }
    }

    pub(super) fn select_workbench_slot(
        &mut self,
        slot: WorkbenchPageSlot,
        out: &mut PawFrameOutput,
    ) {
        self.arm_hover_shrink_guard();
        match slot {
            WorkbenchPageSlot::Builtin(tab) => self.select_workbench_tab(tab, out),
            WorkbenchPageSlot::Plugin { id, .. } => self.select_plugin_panel(id, out),
        }
    }

    pub(super) fn step_workbench_page(
        &mut self,
        enabled_tabs: &[PawTab],
        forward: bool,
        out: &mut PawFrameOutput,
    ) {
        let slots = self.workbench_page_slots(enabled_tabs);
        if slots.len() <= 1 {
            return;
        }
        let cur = self.active_workbench_slot_index(&slots);
        let next = if forward {
            (cur + 1) % slots.len()
        } else {
            (cur + slots.len() - 1) % slots.len()
        };
        if let Some(target) = slots.get(next).cloned() {
            self.select_workbench_slot(target, out);
        }
    }

    pub(super) fn select_workbench_tab(&mut self, tab: PawTab, out: &mut PawFrameOutput) {
        if self.active_tab != tab || self.active_plugin_id.is_some() {
            self.arm_hover_shrink_guard();
            self.active_plugin_id = None;
            self.active_tab = tab;
            self.has_opened_once = true;
            self.opened_from_strip = false;
            self.temp_unlisted_tab = None;
            self.clipboard_tab.reset_interaction();
            self.shelf_tab.close_menu();
            self.todo_time_open = false;
            self.todo_templates_open = false;
            self.measured_tab_panel_h = None;
            self.refresh_panel_size_hint_for_active_page();
            out.commands.push(StageCommand::SetPawTab(tab));
            out.animating = true;
        }
    }

    /// 渲染百宝袋顶栏（`height = 24.0 * s`）：
    /// - 左区显示百宝袋徽章、当前页面标题和该页的常用操作。
    /// - 中区：日期与时间 `"{M}月{D}日 周{一..日}  {HH}:{MM}"` + 待处理提醒小铃铛红点；
    /// - 右区：上下文轻量动作（刷新/返回）+ 固定图钉 + 渐开线设置齿轮。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_workbench_header(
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
        let mut selected_tab: Option<PawTab> = None;
        let mut back_from_inbox = false;
        let mut open_inbox = false;

        let calendar_theme = (!inbox && self.active_plugin_id.is_none() && tab == PawTab::Calendar)
            .then(|| super::calendar_tab::calendar_page_theme(body.settings.desktop_skin, &skin));
        let date_ink = calendar_theme.map_or(skin.text_secondary, |theme| theme.secondary);
        let time_ink = calendar_theme.map_or(skin.text_primary, |theme| theme.primary);

        let weekday_cn = match now.weekday() {
            chrono::Weekday::Mon => "一",
            chrono::Weekday::Tue => "二",
            chrono::Weekday::Wed => "三",
            chrono::Weekday::Thu => "四",
            chrono::Weekday::Fri => "五",
            chrono::Weekday::Sat => "六",
            chrono::Weekday::Sun => "日",
        };
        let date = ui.painter().layout_no_wrap(
            format!("{}月{}日 周{}", now.month(), now.day(), weekday_cn),
            tfont(Surface::Panel, TypeRole::Callout, s),
            date_ink,
        );
        let time = ui.painter().layout_no_wrap(
            now.format("%H:%M").to_string(),
            tfont(Surface::Panel, TypeRole::Headline, s),
            time_ink,
        );
        let date_gap = 6.5 * s;
        let stamp_width = date.size().x + date_gap + time.size().x;
        let stamp_left = hdr_rect.center().x - stamp_width * 0.5;
        let stamp_right = stamp_left + stamp_width;
        // 待处理提醒全部并排展示在收起态胶囊上，展开面板顶栏不再展示「待处理提醒」铃铛入口。
        let show_bell = false;
        let bell_width = 0.0;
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
            let close_resp = small_circle_btn(&mut sub, "×", s, "收起");
            controls.push(close_rect.expand(2.0 * s));
            *close_now |= close_resp.clicked();
            right_cursor = close_rect.left() - 4.0 * s;
        }

        let gear_sz = 20.0 * s;
        let gear_rect = Rect::from_min_size(
            Pos2::new(right_cursor - gear_sz, cy - gear_sz * 0.5),
            Vec2::splat(gear_sz),
        );
        let gear = header_gear_at(ui, gear_rect, s, &skin);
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
            let label = if self.pinned_open { "取消固定" } else { "固定百宝袋" };
            egui::WidgetInfo::selected(egui::WidgetType::Button, true, self.pinned_open, label)
        });
        if pin.clicked() && !gesture_owns_click {
            self.pinned_open = !self.pinned_open;
            ui.ctx().request_repaint();
        }
        let ink = if self.pinned_open {
            ui.painter().rect_filled(pin_rect.shrink(s), 6.0 * s, skin.selected_pill);
            crate::ui::island_paint::page_domain_colors(tab, &skin).accent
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
                    PawTab::Todo => {
                        let t_resp = header_action_pill_right_inner(
                            ui,
                            "hdr_todo_templates",
                            &mut right_cursor,
                            cy,
                            "模板",
                            None,
                            self.todo_templates_open,
                            None,
                            false,
                            s,
                        );
                        controls.push(t_resp.rect.expand(1.5 * s));
                        if t_resp.clicked() && !gesture_owns_click {
                            let next = !self.todo_templates_open;
                            self.todo_templates_open = next;
                            if next {
                                self.todo_composer = TodoComposer::Closed;
                                self.todo_time_open = false;
                            }
                            ui.ctx().request_repaint();
                        }
                    }
                    PawTab::Weather => {
                        if body.settings.weather_enabled {
                            if self.weather_solar_open {
                                let b_resp = header_action_pill_right(
                                    ui,
                                    "hdr_weather_solar_back",
                                    &mut right_cursor,
                                    cy,
                                    "← 返回",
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
                                let r_resp = weather_refresh_button(ui, &mut right_cursor, cy, s, &skin);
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
                            "仅保存在本机".to_owned(),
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
                        if body.settings.stock_watch.enabled {
                            if matches!(self.stock_state.subview, stock_tab::StockSubview::Add) {
                                let b_resp = header_action_pill_right(
                                    ui,
                                    "hdr_stock_back",
                                    &mut right_cursor,
                                    cy,
                                    "← 返回",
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
                                &skin,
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
                                label,
                                min_label,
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

            // 1d. 展开态顶栏同步保留未读提醒图标（微信/企微/钉钉/QQ 等），展开后依然触手可及、一键直达
            if body.settings.paw_treasure_bag_events && !body.bag.items.is_empty() {
                let mut clicked_notice: Option<PawBagPendingItem> = None;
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
                    if !gesture_owns_click && resp.clicked() {
                        clicked_notice = Some(item.clone());
                    }
                    right_cursor = btn_rect.left() - 2.5 * s;
                }
                if let Some(item) = clicked_notice {
                    if item.icon == PawBagIcon::Todo {
                        self.switch_tab(PawTab::Todo, enabled_tabs, out);
                    } else if matches!(item.action, PawBagAction::OpenMessenger(_)) {
                        self.execute_bag_action(
                            item.action,
                            body.settings.paw_default_tab,
                            false,
                            close_now,
                            out,
                        );
                    } else {
                        self.execute_reminder_item(
                            item,
                            body.settings.paw_default_tab,
                            false,
                            close_now,
                            out,
                        );
                    }
                }
            }
        }
        let right_zone_min_x = right_cursor;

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
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "百宝袋")
        });
        let orb_resp = if is_top_fixed {
            orb_resp
        } else {
            orb_resp.on_hover_cursor(CursorIcon::PointingHand)
        };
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
            let btn = small_circle_btn(&mut sub, "←", s, "返回");
            controls.push(back_rect.expand(2.0 * s));
            back_from_inbox = btn.clicked();
            title_x = back_rect.right() + 5.0 * s;
            format!("待处理提醒 ({pending_count})")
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
                let btn = small_circle_btn(&mut sub, "←", s, "返回");
                controls.push(back_rect.expand(2.0 * s));
                if btn.clicked() {
                    self.toolbox_state.step_back();
                }
                title_x = back_rect.right() + 5.0 * s;
            }
            let title = match tab {
                PawTab::Music => "音乐",
                PawTab::Todo => "待办清单",
                PawTab::Water => "喝水提醒",
                PawTab::Focus => "专注",
                PawTab::Sedentary => "久坐提醒",
                PawTab::Weather if self.weather_solar_open => "日出日落",
                PawTab::Weather => "天气",
                PawTab::Calendar => {
                    title_ink = time_ink;
                    if self.calendar_composer_open {
                        if super::calendar_tab::is_calendar_composer_editing(ui.ctx()) {
                            "编辑日程"
                        } else {
                            "新建日程"
                        }
                    } else {
                        "日程"
                    }
                }
                PawTab::Shelf => {
                    title_ink = shelf_page_theme(body.settings.desktop_skin, &skin).primary;
                    "置物架"
                }
                PawTab::Clipboard => {
                    if ui.input(|input| !input.raw.hovered_files.is_empty()) {
                        selected_tab = Some(PawTab::Shelf);
                    }
                    title_ink = clipboard_page_theme(body.settings.desktop_skin, &skin).primary;
                    "剪贴板"
                }
                PawTab::Mail => "邮箱",
                PawTab::AiQuota => {
                    if super::ai_sessions_is_active(body.settings) {
                        "AI"
                    } else {
                        "AI 额度"
                    }
                }
                PawTab::Care => "进宝养护",
                PawTab::Wireless => "无线设备",
                PawTab::Stock => match &self.stock_state.subview {
                    stock_tab::StockSubview::Home => "今日行情",
                    stock_tab::StockSubview::Add => "添加自选",
                    stock_tab::StockSubview::Detail(_) => "个股详情",
                },
                PawTab::Toolbox => self.toolbox_state.header_title(),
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
                stock_header_status_badge(self.stock_snapshot.as_deref());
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
                    format!("已完成 {todo_done}/{todo_total}"),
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
            && super::ai_sessions_is_active(body.settings);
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
            let sess_text_w = ui
                .painter()
                .layout_no_wrap(
                    "会话".to_owned(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_primary,
                )
                .size()
                .x;
            let quota_text_w = ui
                .painter()
                .layout_no_wrap(
                    "额度".to_owned(),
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
        let compact_width = bell_width + time.size().x;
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
                        "会话",
                        "peeko_hdr_ai_subtab_sessions",
                        dot_col,
                    ),
                    (
                        AiSubTab::Quota,
                        quota_rect,
                        "额度",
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
            let label = "＋ 新增";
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
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "待处理提醒")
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

        if back_from_inbox || open_inbox {
            self.set_reminders_page(open_inbox);
            out.animating = true;
        }
        if let Some(target) = selected_tab {
            self.switch_tab(target, enabled_tabs, out);
        }

        WorkbenchHeaderZones {
            controls,
            paw_orb: orb_rect,
        }
    }

    /// 渲染面板两侧圆形翻页箭头 `<` `>`、底部弹簧居中页码豆与顶/底滚轮顺滑切页。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_workbench_pager_chrome(
        &mut self,
        ui: &mut egui::Ui,
        panel_rect: Rect,
        top_hdr_bottom_y: f32,
        _enabled_tabs: &[PawTab],
        visual_pages: &[VisualPage],
        active_ai_provider: Option<crate::assist::ai_quota::AiProvider>,
        panel_interactive: bool,
        reduce_motion: bool,
        d_s: f32,
        out: &mut PawFrameOutput,
    ) -> (Vec<Rect>, Option<Rect>) {
        let mut side_chevron_rects = Vec::with_capacity(2);
        let mut slots = Vec::with_capacity(visual_pages.len() + self.plugin_panels.len());
        for vp in visual_pages {
            slots.push(WorkbenchPageSlot::Builtin(vp.representative));
        }
        for snap in &self.plugin_panels {
            slots.push(WorkbenchPageSlot::Plugin {
                id: snap.plugin_id.clone(),
                name: snap.name.clone(),
            });
        }
        if self.reminders_page_open || slots.len() <= 1 {
            return (side_chevron_rects, None);
        }

        let ctx = ui.ctx().clone();
        let skin = active_desktop_skin(&ctx);
        let active_idx = self.active_workbench_slot_index(&slots);
        let mut target_slot: Option<WorkbenchPageSlot> = None;

        // 1. 左右两侧圆形翻页箭头 `<` `>`
        let panel_w = panel_rect.width();
        let chevron_cx = if panel_w >= 380.0 {
            18.0 * d_s
        } else {
            13.0 * d_s
        };
        let chev_r = if panel_w >= 380.0 { 9.0 * d_s } else { 8.0 * d_s };
        let chev_y = (panel_rect.top() + 86.0 * d_s)
            .max(top_hdr_bottom_y + 16.0 * d_s)
            .min(panel_rect.bottom() - 32.0 * d_s);
        let hit_size = Vec2::new(24.0 * d_s, 28.0 * d_s);

        let left_c = Pos2::new(panel_rect.left() + chevron_cx, chev_y);
        let right_c = Pos2::new(panel_rect.right() - chevron_cx, chev_y);
        let left_hit = Rect::from_center_size(left_c, hit_size);
        let right_hit = Rect::from_center_size(right_c, hit_size);

        let sense = if panel_interactive {
            Sense::click()
        } else {
            Sense::hover()
        };
        let left_resp = ui
            .interact(left_hit, ui.id().with("peeko_pager_chev_left"), sense)
            .on_hover_cursor(CursorIcon::PointingHand);
        left_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, panel_interactive, "上一页")
        });
        let right_resp = ui
            .interact(right_hit, ui.id().with("peeko_pager_chev_right"), sense)
            .on_hover_cursor(CursorIcon::PointingHand);
        right_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, panel_interactive, "下一页")
        });

        let anim_hv = if reduce_motion { 0.0 } else { 0.12 };
        let anim_pr = if reduce_motion { 0.0 } else { 0.08 };
        let lh = ctx.animate_bool_with_time(left_resp.id.with("hv"), left_resp.hovered(), anim_hv);
        let lp = ctx.animate_bool_with_time(
            left_resp.id.with("pr"),
            left_resp.is_pointer_button_down_on(),
            anim_pr,
        );
        let rh =
            ctx.animate_bool_with_time(right_resp.id.with("hv"), right_resp.hovered(), anim_hv);
        let rp = ctx.animate_bool_with_time(
            right_resp.id.with("pr"),
            right_resp.is_pointer_button_down_on(),
            anim_pr,
        );

        paint_chevron_btn(ui.painter(), left_c, chev_r, -1.0, lh, lp, &skin, d_s);
        paint_chevron_btn(ui.painter(), right_c, chev_r, 1.0, rh, rp, &skin, d_s);

        if panel_interactive && left_resp.clicked() {
            let prev = (active_idx + slots.len() - 1) % slots.len();
            target_slot = slots.get(prev).cloned();
        } else if panel_interactive && right_resp.clicked() {
            let next = (active_idx + 1) % slots.len();
            target_slot = slots.get(next).cloned();
        }
        side_chevron_rects.push(left_hit);
        side_chevron_rects.push(right_hit);

        // 2. 底部居中极简单色微图标 Dock 栏
        if self.page_dot_widths.len() != slots.len() {
            self.page_dot_widths = (0..slots.len())
                .map(|i| if i == active_idx { 1.0 } else { 0.0 })
                .collect();
        } else {
            let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
            let k = if reduce_motion {
                1.0
            } else {
                1.0 - (-dt * 20.0).exp()
            };
            for (i, w) in self.page_dot_widths.iter_mut().enumerate() {
                let goal = if i == active_idx { 1.0 } else { 0.0 };
                let next = *w + (goal - *w) * k;
                if (goal - next).abs() > 0.01 {
                    *w = next;
                    out.animating = true;
                } else {
                    *w = goal;
                }
            }
        }

        let dock_cy = panel_rect.bottom() - 13.5 * d_s;
        let avail_w = (panel_rect.width() - 82.0 * d_s).max(60.0 * d_s);
        let count = slots.len().max(1) as f32;
        let slot_gap = 1.5 * d_s;
        let max_cell_w = ((avail_w - slot_gap * (count - 1.0)) / count).clamp(15.0 * d_s, 25.0 * d_s);
        let cell_h = 19.0 * d_s;
        let total_dock_w = max_cell_w * count + slot_gap * (count - 1.0);

        // 透明 Dock 条包围盒（供无头测试与底部抓取避让定位，零描边零底色）
        let strip_w = (total_dock_w + 8.0 * d_s).max(44.0 * d_s);
        let strip_h = (21.5 * d_s).min(21.9);
        let strip_rect = Rect::from_center_size(
            Pos2::new(panel_rect.center().x, dock_cy),
            Vec2::new(strip_w, strip_h),
        );
        ui.painter().add(egui::Shape::rect_filled(
            strip_rect,
            7.0 * d_s,
            Color32::TRANSPARENT,
        ));

        let idle_ink = dock_idle_icon_ink(&skin);
        let (dock_active_bg, dock_active_border, active_ink) = dock_active_pill_style(&skin);
        let hover_ink = ensure_contrast_over(skin.text_primary, skin.hover_fill, 4.5);
        let pill_rad = if skin.is_liquid_glass { cell_h * 0.5 } else { 6.5 * d_s };
        let dock_left_x = panel_rect.center().x - total_dock_w * 0.5;

        // iOS 26 液态玻璃浮动底部 Dock 槽 + 速度驱动弹性拉伸滑动水晶透镜
        if skin.is_liquid_glass {
            let track_rect = Rect::from_center_size(
                Pos2::new(panel_rect.center().x, dock_cy),
                Vec2::new(total_dock_w + 6.0 * d_s, cell_h + 2.5 * d_s),
            );
            let track_rad = track_rect.height() * 0.5;
            ui.painter().rect_filled(
                track_rect,
                track_rad,
                Color32::from_rgba_unmultiplied(245, 249, 255, 86),
            );
            if let Some(track_rim) = crate::ui::theme::build_ios26_fresnel_rim_mesh(
                track_rect,
                track_rad,
                (1.1 * d_s).clamp(0.9, 1.7),
                0.68,
                d_s,
                crate::ui::theme::LiquidGlassLightState::default(),
                true,
            ) {
                ui.painter().add(track_rim);
            }

            let target_lens_x = dock_left_x + (active_idx as f32) * (max_cell_w + slot_gap) + max_cell_w * 0.5;
            let lens_id = Id::new("peeko_ios26_dock_lens_spring");
            let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
            let (mut lens_x, mut lens_vx, mut prev_count) = ctx
                .data(|d| d.get_temp::<(f32, f32, usize)>(lens_id))
                .unwrap_or((target_lens_x, 0.0, slots.len()));
            if prev_count != slots.len()
                || (lens_x - target_lens_x).abs() > total_dock_w.max(80.0)
            {
                lens_x = target_lens_x;
                lens_vx = 0.0;
                prev_count = slots.len();
            } else {
                let lens_moving = crate::ui::motion::step_spring_1d(
                    &mut lens_x,
                    &mut lens_vx,
                    target_lens_x,
                    dt,
                    crate::ui::motion::SpringPreset::LIQUID_LENS,
                    0.08,
                    reduce_motion,
                );
                if lens_moving {
                    out.animating = true;
                }
            }
            ctx.data_mut(|d| d.insert_temp(lens_id, (lens_x, lens_vx, prev_count)));

            let speed_norm = if reduce_motion {
                0.0
            } else {
                (lens_vx.abs() / 420.0).clamp(0.0, 1.0)
            };
            let lens_w = max_cell_w * (1.0 + 0.34 * speed_norm);
            let lens_h = cell_h * (1.0 - 0.09 * speed_norm);
            let lens_rect = Rect::from_center_size(
                Pos2::new(lens_x, dock_cy),
                Vec2::new(lens_w, lens_h),
            );
            crate::ui::theme::paint_ios26_glass_droplet(
                ui.painter(),
                lens_rect,
                lens_h * 0.5,
                speed_norm * 0.65,
                0.0,
                true,
                1.0,
                d_s,
            );
        }

        let mut hovered_tip: Option<(Rect, String)> = None;
        let mut cur_x = dock_left_x;
        for (i, slot) in slots.iter().enumerate() {
            let cell_rect = Rect::from_min_size(
                Pos2::new(cur_x, dock_cy - cell_h * 0.5),
                Vec2::new(max_cell_w, cell_h),
            );
            let resp = ui
                .interact(cell_rect, ui.id().with(("peeko_pager_dot", i)), sense)
                .on_hover_cursor(CursorIcon::PointingHand);
            let is_active = i == active_idx;
            let is_hovered = resp.hovered() && panel_interactive;
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    panel_interactive,
                    is_active,
                    slot.label(),
                )
            });

            let active_t = self.page_dot_widths.get(i).copied().unwrap_or(if is_active { 1.0 } else { 0.0 });
            let (icon_center, icon_sz, icon_col) = if is_active {
                if !skin.is_liquid_glass {
                    ui.painter().rect_filled(cell_rect, pill_rad, dock_active_bg);
                    ui.painter().rect_stroke(
                        cell_rect,
                        pill_rad,
                        Stroke::new((1.0 * d_s).max(1.0), dock_active_border),
                        StrokeKind::Inside,
                    );
                }
                (
                    cell_rect.center(),
                    (14.8 * d_s).min(max_cell_w * 0.72),
                    mix_rgb(idle_ink, active_ink, active_t.clamp(0.55, 1.0)),
                )
            } else if is_hovered {
                if skin.is_liquid_glass {
                    crate::ui::theme::paint_ios26_glass_droplet(
                        ui.painter(),
                        cell_rect.shrink(0.5 * d_s),
                        (cell_h - d_s) * 0.5,
                        0.65,
                        if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 },
                        false,
                        0.72,
                        d_s,
                    );
                } else {
                    ui.painter().rect_filled(cell_rect, pill_rad, skin.hover_fill);
                }
                (
                    cell_rect.center(),
                    (14.4 * d_s).min(max_cell_w * 0.72),
                    hover_ink,
                )
            } else {
                (
                    cell_rect.center(),
                    (14.4 * d_s).min(max_cell_w * 0.72),
                    idle_ink,
                )
            };

            match slot {
                WorkbenchPageSlot::Builtin(PawTab::AiQuota) => {
                    use crate::assist::ai_quota::AiProvider;
                    let mut painted_brand = false;
                    match active_ai_provider {
                        Some(AiProvider::Kiro) => {
                            super::icons::paint_kiro_dock_monochrome(
                                ui.painter(),
                                icon_center,
                                icon_sz,
                                icon_col,
                            );
                            painted_brand = true;
                        }
                        Some(provider) if !provider.icon_keeps_brand_palette() => {
                            let logo_sz = (icon_sz * 0.96).clamp(11.0 * d_s, 15.0 * d_s);
                            if super::ai_quota_tab::paint_pixel_snapped_logo_tinted(
                                ui.painter(),
                                ui.ctx(),
                                icon_center,
                                logo_sz,
                                provider,
                                icon_col,
                                1.0,
                            ) {
                                painted_brand = true;
                            }
                        }
                        _ => {}
                    }
                    if !painted_brand {
                        super::icons::paint_tab_vector_icon(
                            ui.painter(),
                            PawTab::AiQuota,
                            icon_center,
                            icon_sz,
                            icon_col,
                        );
                    }
                }
                WorkbenchPageSlot::Builtin(tab) => {
                    super::icons::paint_tab_vector_icon(
                        ui.painter(),
                        *tab,
                        icon_center,
                        icon_sz,
                        icon_col,
                    );
                }
                WorkbenchPageSlot::Plugin { .. } => {
                    super::tab_helpers::paint_sparkle_4pt(
                        ui.painter(),
                        icon_center,
                        icon_sz * 0.44,
                        icon_col,
                    );
                }
            }

            if is_hovered {
                hovered_tip = Some((cell_rect, slot.label().to_owned()));
            }
            if panel_interactive && resp.clicked() && !is_active {
                target_slot = Some(slot.clone());
            }
            cur_x += max_cell_w + slot_gap;
        }

        if let Some((cell_rect, label)) = hovered_tip {
            let tip_painter = ctx.layer_painter(egui::LayerId::new(
                Order::Tooltip,
                Id::new("peeko_pager_dock_tooltip"),
            ));
            let tip_bg = skin.surface_elevated;
            let tip_fg = ensure_contrast_over(skin.text_primary, tip_bg, 4.6);
            let galley = tip_painter.layout_no_wrap(
                label,
                tfont(Surface::Panel, TypeRole::Caption, d_s),
                tip_fg,
            );
            let tip_w = galley.size().x + 11.0 * d_s;
            let tip_h = (galley.size().y + 5.0 * d_s).max(17.0 * d_s);
            let min_cx = panel_rect.left() + 6.0 * d_s + tip_w * 0.5;
            let max_cx = (panel_rect.right() - 6.0 * d_s - tip_w * 0.5).max(min_cx);
            let tip_cx = cell_rect.center().x.clamp(min_cx, max_cx);
            let tip_rect = Rect::from_center_size(
                Pos2::new(tip_cx, cell_rect.top() - 4.0 * d_s - tip_h * 0.5),
                Vec2::new(tip_w, tip_h),
            );
            let tip_rad = tip_h * 0.5;
            if skin.is_liquid_glass {
                crate::ui::theme::paint_ios26_glass_droplet(
                    &tip_painter,
                    tip_rect,
                    tip_rad,
                    0.55,
                    0.0,
                    true,
                    0.96,
                    d_s,
                );
            } else {
                soft_card_shadow(&tip_painter, tip_rect, tip_rad);
                tip_painter.rect_filled(tip_rect, tip_rad, tip_bg);
                tip_painter.rect_stroke(
                    tip_rect,
                    tip_rad,
                    Stroke::new(
                        (1.0_f32 * d_s).max(1.0_f32),
                        mix_rgb(tip_bg, skin.text_primary, 0.18),
                    ),
                    StrokeKind::Inside,
                );
            }
            paint_crisp_galley(
                &tip_painter,
                tip_rect.center() - galley.mesh_bounds.center().to_vec2(),
                galley,
                tip_fg,
            );
        }

        // 3. 指针位于面板内且未被当前页滚动列表/控件接管时，滚轮顺滑切页
        if target_slot.is_none() && panel_interactive && !out.editing_text {
            let top_hdr_zone = Rect::from_min_max(
                panel_rect.min,
                Pos2::new(panel_rect.max.x, top_hdr_bottom_y.max(panel_rect.min.y + 26.0 * d_s)),
            );
            let bot_dots_zone = Rect::from_min_max(
                Pos2::new(panel_rect.min.x, panel_rect.bottom() - 25.0 * d_s),
                panel_rect.max,
            );
            let ptr_in_wheel_zone = ctx
                .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()))
                .is_some_and(|p| {
                    if !panel_rect.contains(p) {
                        return false;
                    }
                    let in_top_hdr = top_hdr_zone.contains(p);
                    let in_bot_dots = bot_dots_zone.contains(p);
                    in_top_hdr || in_bot_dots || !super::is_panel_wheel_owned(ui.ctx())
                });
            if ptr_in_wheel_zone {
                let pass_nr = ctx.cumulative_pass_nr();
                let (scroll, now_t) =
                    ctx.input(|i| (i.raw_scroll_delta.y + i.raw_scroll_delta.x, i.time));
                if scroll.abs() > 0.1 {
                    let wheel_id = Id::new("peeko_pager_wheel_accum");
                    let (mut accum, mut last_at, mut last_step_at, mut last_step_pass) = ctx
                        .data(|d| d.get_temp::<(f32, f64, f64, u64)>(wheel_id))
                        .unwrap_or((0.0, 0.0, -1.0, u64::MAX));
                    if (now_t > 0.0 && (now_t - last_at).abs() > 0.20) || accum * scroll < 0.0 {
                        accum = 0.0;
                    }
                    last_at = now_t;
                    accum += scroll;
                    let step_ready = pass_nr != last_step_pass
                        && (now_t <= 0.0
                            || last_step_at < 0.0
                            || (now_t - last_step_at).abs() >= 0.08);
                    if accum.abs() >= 8.0 && step_ready {
                        let forward = accum < 0.0;
                        accum = 0.0;
                        last_step_at = now_t;
                        last_step_pass = pass_nr;
                        let next = if forward {
                            (active_idx + 1) % slots.len()
                        } else {
                            (active_idx + slots.len() - 1) % slots.len()
                        };
                        target_slot = slots.get(next).cloned();
                        ctx.input_mut(|i| {
                            i.raw_scroll_delta = Vec2::ZERO;
                            i.smooth_scroll_delta = Vec2::ZERO;
                        });
                    }
                    ctx.data_mut(|d| {
                        d.insert_temp(wheel_id, (accum, last_at, last_step_at, last_step_pass))
                    });
                }
            }
        }

        if let Some(target) = target_slot {
            self.select_workbench_slot(target, out);
        }

        (side_chevron_rects, Some(strip_rect))
    }
}

pub(super) fn workbench_text(
    ui: &mut egui::Ui,
    value: impl Into<String>,
    size: f32,
    weight: Weight,
    color: Color32,
) -> egui::Response {
    let s = active_drawer_scale(ui.ctx());
    let role = if size >= 14.5 {
        TypeRole::Title2
    } else if size >= 12.6 {
        TypeRole::Headline
    } else if size >= 12.0 {
        TypeRole::Body
    } else if size >= 11.2 {
        TypeRole::Callout
    } else if size >= 10.6 {
        TypeRole::Footnote
    } else {
        TypeRole::Caption
    };
    let text = egui::RichText::new(value)
        .font(tfont_w(Surface::Panel, role, weight, s))
        .color(color);
    ui.add(egui::Label::new(text).truncate())
}

#[allow(dead_code)]
pub(super) fn workbench_number(
    ui: &mut egui::Ui,
    number: impl Into<String>,
    unit: &str,
    color: Color32,
) {
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let number = ui
        .painter()
        .layout_no_wrap(number.into(), tfont(Surface::Panel, TypeRole::Display, s), color);
    let unit = (!unit.is_empty()).then(|| {
        ui.painter().layout_no_wrap(
            unit.to_owned(),
            crate::ui::theme::display_unit_font(Surface::Panel, s),
            skin.text_secondary,
        )
    });
    let bounds = number.mesh_bounds;
    let unit_width = unit.as_ref().map_or(0.0, |g| g.size().x + 5.5 * s);
    let (row, _) = ui.allocate_exact_size(
        Vec2::new(bounds.width() + unit_width, bounds.height().max(30.0 * s)),
        Sense::hover(),
    );
    let baseline = row.center().y + bounds.height() * 0.5;
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(row.left() - bounds.min.x, baseline - bounds.max.y),
        number,
        color,
    );
    if let Some(unit) = unit {
        let ink = unit.mesh_bounds;
        let x = row.left() + bounds.width() + 5.5 * s;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(x - ink.min.x, baseline - ink.max.y - s),
            unit,
            skin.text_secondary,
        );
    }
}

/// 计算底部 Dock 当前选中项的雾蓝高亮框底色、不透明内描边与高对比度图标前景色。
/// 底色与描边均经 `mix_rgb` 预混合保持 100% 不透明，杜绝深色/磨砂主题过曝发白与圆角白点伪影。
pub(crate) fn dock_active_pill_style(
    skin: &crate::ui::theme::DesktopSkinPalette,
) -> (Color32, Color32, Color32) {
    if skin.is_liquid_glass {
        let ink = ensure_contrast_over(Color32::from_rgb(38, 86, 128), Color32::WHITE, 4.6);
        (Color32::TRANSPARENT, Color32::TRANSPARENT, ink)
    } else if skin.is_dark {
        let bg = mix_rgb(skin.surface, Color32::from_rgb(82, 138, 184), 0.28);
        let border = mix_rgb(bg, Color32::from_rgb(138, 190, 236), 0.42);
        let ink = ensure_contrast_over(Color32::from_rgb(176, 218, 252), bg, 4.6);
        (bg, border, ink)
    } else {
        let bg = Color32::from_rgb(228, 240, 250);
        let border = mix_rgb(bg, Color32::from_rgb(150, 190, 224), 145.0 / 255.0);
        let ink = ensure_contrast_over(Color32::from_rgb(38, 86, 128), bg, 4.6);
        (bg, border, ink)
    }
}

/// 计算底部 Dock 未选中图标前景色：
/// - 杜绝将 `text_muted` 向 `surface` 压暗/冲淡导致磨砂透底在纯白或纯黑壁纸下对比度坍塌；
/// - 深色实时毛玻璃主题（流光幻彩 / 深空磨砂等）按叠在纯白窗口上的最差合成底色做对比度保底；
/// - 浅色实时毛玻璃主题（液态玻璃 / 晴雪磨砂等）按叠在纯黑壁纸上的最差合成底色做对比度保底。
pub(crate) fn dock_idle_icon_ink(skin: &crate::ui::theme::DesktopSkinPalette) -> Color32 {
    let translucent = skin.uses_backdrop_blur || skin.surface_glass.a() < 245;
    if skin.is_dark {
        if translucent {
            let alpha = (f32::from(skin.surface_glass.a()) / 255.0).clamp(0.68, 0.90);
            let worst_bright_backdrop =
                mix_rgb(Color32::WHITE, skin.surface, (alpha * 0.90).clamp(0.66, 0.76));
            let lifted = mix_rgb(skin.text_secondary, skin.text_primary, 0.52);
            ensure_contrast_over(lifted, worst_bright_backdrop, 3.8)
        } else {
            ensure_contrast_over(skin.text_secondary, skin.surface, 5.5)
        }
    } else if translucent {
        let alpha = (f32::from(skin.surface_glass.a()) / 255.0).clamp(0.62, 0.92);
        let worst_dark_backdrop = mix_rgb(Color32::BLACK, skin.surface, alpha);
        ensure_contrast_over(skin.text_secondary, worst_dark_backdrop, 4.5)
    } else {
        ensure_contrast_over(
            mix_rgb(skin.text_muted, skin.text_secondary, 0.55),
            skin.surface,
            4.8,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_settings_route_to_the_current_function() {
        use SettingsSection::*;
        let destinations = [
            Lyrics, Todos, Hydration, FocusTimer, Sedentary, Weather,
            Calendar, Shelf, Clipboard, Mail, AiQuota, PetCare, Wireless, StockWatch, Plugins,
        ];
        for (tab, destination) in PawTab::ALL.into_iter().zip(destinations) {
            assert!(matches!(
                workbench_settings_command(tab, None, false),
                StageCommand::OpenSettingsSection(section) if section == destination
            ));
        }
        assert!(matches!(
            workbench_settings_command(PawTab::Weather, None, true),
            StageCommand::OpenSettingsSection(ReminderRouting)
        ));
        assert!(matches!(
            workbench_settings_command(PawTab::Music, Some("hello-status"), false),
            StageCommand::OpenPluginSettings(plugin) if plugin == "hello-status"
        ));
    }

    #[test]
    fn expanded_headers_align_date_and_time_on_one_baseline() {
        use chrono::TimeZone;
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_reduce_motion: true,
            paw_treasure_bag_events: true,
            weather_enabled: true,
            calendar_enabled: true,
            ..Default::default()
        };
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let media = MediaSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
        let now = chrono::Local.with_ymd_and_hms(2026, 11, 25, 22, 3, 0).unwrap();
        let mut panel = PawPanelState::default();
        let mut reference = None;
        for tab in PawTab::ALL {
            panel.active_tab = tab;
            let out = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    let mut body = PawPanelBodyData {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &service,
                        recent_otps: &[],
                        media: Some(&media),
                        lyrics: None,
                        calendar: None,
                        bag: &bag,
                        unreads_count: 1,
                    };
                    panel.render_workbench_header(
                        ui, &PawTab::ALL, &mut body, &style, true, false,
                        &mut false, &mut PawFrameOutput::default(),
                    );
                });
            });
            let text = |value: &str| out.shapes.iter().find_map(|entry| match &entry.shape {
                egui::Shape::Text(text) if text.galley.text() == value => Some(text),
                _ => None,
            }).unwrap_or_else(|| panic!("{tab:?} 缺少顶栏文字 {value}"));
            let date = text("11月25日 周三");
            let time = text("22:03");
            let baseline_y = |text: &egui::epaint::TextShape|
                text.pos.y + galley_baseline_y(&text.galley);
            assert!((baseline_y(date) - baseline_y(time)).abs() < 0.01, "{tab:?}");
            let positions = (date.pos, time.pos);
            assert_eq!(*reference.get_or_insert(positions), positions, "{tab:?}");
            if tab == PawTab::Todo {
                assert_eq!(text("待办清单").galley.job.sections.len(), 1);
            }
            if tab == PawTab::Calendar {
                let title = text("日程");
                let add = text("＋ 新增");
                assert!(add.pos.x > title.pos.x && add.pos.x < date.pos.x);
            }
        }
    }

    #[test]
    fn visual_pages_keep_health_and_storage_tabs_independent() {
        let pages = build_visual_pages(&PawTab::ALL, None, PawTab::Music);
        assert_eq!(
            pages.iter().map(|page| page.representative).collect::<Vec<_>>(),
            PawTab::ALL,
        );

        for (first, second) in [
            (PawTab::Water, PawTab::Sedentary),
            (PawTab::Shelf, PawTab::Clipboard),
        ] {
            let enabled = [first, PawTab::Music];
            let pages = build_visual_pages(&enabled, Some(second), second);
            assert_eq!(pages.len(), 3);
            assert!(pages[0].contains(first) && !pages[0].contains(second));
            assert!(pages[2].contains(second));
            assert_eq!(step_visual_page(&enabled, Some(second), second, true), first);
            assert_eq!(step_visual_page(&enabled, Some(second), first, false), second);
            assert_eq!(visual_pages_for(&enabled, Some(first), first), enabled);
        }
    }

    #[test]
    fn workbench_stepping_cycles_across_builtin_tabs_and_plugin_panels() {
        let mut state = PawPanelState::default();
        state.active_tab = PawTab::Music;
        let enabled = [PawTab::Music, PawTab::Todo];
        state.set_plugin_panels(
            vec![
                pawkit_core::PluginPanelSnapshot {
                    plugin_id: "alpha".into(),
                    name: "阿尔法".into(),
                    tree: pawkit_core::WidgetTree::default(),
                    status_text: "就绪".into(),
                },
                pawkit_core::PluginPanelSnapshot {
                    plugin_id: "beta".into(),
                    name: "贝塔".into(),
                    tree: pawkit_core::WidgetTree::default(),
                    status_text: "就绪".into(),
                },
            ],
            Vec::new(),
        );

        let mut out = PawFrameOutput::default();
        // Music -> Todo -> alpha -> beta -> Music
        state.step_workbench_page(&enabled, true, &mut out);
        assert_eq!(state.active_tab, PawTab::Todo);
        assert_eq!(state.active_plugin_id, None);

        state.step_workbench_page(&enabled, true, &mut out);
        assert_eq!(state.active_plugin_id.as_deref(), Some("alpha"));

        state.step_workbench_page(&enabled, true, &mut out);
        assert_eq!(state.active_plugin_id.as_deref(), Some("beta"));

        state.step_workbench_page(&enabled, true, &mut out);
        assert_eq!(state.active_tab, PawTab::Music);
        assert_eq!(state.active_plugin_id, None);

        // Music -> backward -> beta
        state.step_workbench_page(&enabled, false, &mut out);
        assert_eq!(state.active_plugin_id.as_deref(), Some("beta"));

        // Selecting active_tab clears active_plugin_id even when active_tab matches
        state.select_workbench_tab(PawTab::Music, &mut out);
        assert_eq!(state.active_tab, PawTab::Music);
        assert_eq!(state.active_plugin_id, None);
    }

    #[test]
    fn calendar_composer_and_weather_solar_headers_match_subpage_chrome() {
        use chrono::TimeZone;
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_reduce_motion: true,
            weather_enabled: true,
            calendar_enabled: true,
            ..Default::default()
        };
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let media = MediaSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
        let now = chrono::Local.with_ymd_and_hms(2026, 11, 26, 20, 15, 0).unwrap();
        let mut panel = PawPanelState::default();

        let render_hdr = |panel: &mut PawPanelState, daily: &mut DailyState| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let mut body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &service,
                                recent_otps: &[],
                                media: Some(&media),
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            panel.render_workbench_header(
                                ui,
                                &PawTab::ALL,
                                &mut body,
                                &style,
                                true,
                                false,
                                &mut false,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            )
        };
        let has_text = |out: &egui::FullOutput, label: &str| {
            out.shapes.iter().any(|entry| {
                matches!(&entry.shape, egui::Shape::Text(text) if text.galley.text() == label)
            })
        };

        // 1. Calendar full-page composer header
        panel.active_tab = PawTab::Calendar;
        panel.calendar_composer_open = true;
        let cal_out = render_hdr(&mut panel, &mut daily);
        assert!(has_text(&cal_out, "新建日程"));
        assert!(has_text(&cal_out, "仅保存在本机"));
        assert!(!has_text(&cal_out, "＋ 新增"));
        assert!(!has_text(&cal_out, "收起"));

        // 2. Weather solar subpage header back pill
        panel.active_tab = PawTab::Weather;
        panel.weather_solar_open = true;
        let weather_out = render_hdr(&mut panel, &mut daily);
        assert!(has_text(&weather_out, "日出日落"));
        assert!(has_text(&weather_out, "← 返回"));

        // 3. Top-left paw orb in expanded header must not paint an extra outer colored halo ring at rest
        let orb_r = 17.0 * (19.5 / 40.0);
        let has_extra_outer_ring = weather_out.shapes.iter().any(|entry| {
            matches!(
                &entry.shape,
                egui::Shape::Circle(circle)
                    if circle.center.x < 30.0
                        && circle.stroke.width > 0.5
                        && circle.fill == Color32::TRANSPARENT
                        && circle.radius > orb_r + 0.6
            )
        });
        assert!(
            !has_extra_outer_ring,
            "展开态顶栏左上角百宝袋静止时不得绘制额外外圈描边"
        );
    }

    #[test]
    fn dock_idle_icon_ink_stays_crisp_across_all_skins_including_frosted_backdrops() {
        use crate::config::DesktopSkinPreset;
        use crate::ui::theme::{wcag_contrast, DesktopSkinPalette};

        for preset in DesktopSkinPreset::ALL {
            for (minute, sys_dark) in [(10 * 60, false), (22 * 60, true)] {
                let skin = DesktopSkinPalette::resolve(preset, minute, sys_dark);
                let idle = dock_idle_icon_ink(&skin);
                assert!(
                    wcag_contrast(idle, skin.surface) >= 4.5,
                    "{preset:?} 底部 Dock 未选中图标在主底面上对比度不足: {idle:?} over {:?}",
                    skin.surface
                );
                if skin.uses_backdrop_blur {
                    let alpha = (f32::from(skin.surface_glass.a()) / 255.0).clamp(0.55, 0.92);
                    if skin.is_dark {
                        let worst_bright =
                            mix_rgb(Color32::WHITE, skin.surface, (alpha * 0.90).min(0.76));
                        assert!(
                            wcag_contrast(idle, worst_bright) >= 3.8,
                            "{preset:?} 深色毛玻璃叠白底时底部 Dock 图标对比度不足: {idle:?} over {worst_bright:?}"
                        );
                    } else {
                        let worst_dark = mix_rgb(Color32::BLACK, skin.surface, alpha);
                        assert!(
                            wcag_contrast(idle, worst_dark) >= 4.5,
                            "{preset:?} 浅色毛玻璃叠黑底时底部 Dock 图标对比度不足: {idle:?} over {worst_dark:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn ios26_liquid_glass_dock_lens_glides_and_settles_to_zero_cpu() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        crate::ui::theme::set_desktop_skin(&ctx, DesktopSkinPalette::liquid_glass());
        let pages = build_visual_pages(&PawTab::CORE_PRESET, None, PawTab::Music);
        let mut panel = PawPanelState::default();
        panel.active_tab = PawTab::Music;
        let panel_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 180.0));

        let run_dock = |panel: &mut PawPanelState| -> PawFrameOutput {
            let mut out = PawFrameOutput::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(panel_rect),
                    predicted_dt: 1.0 / 60.0,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let _ = panel.render_workbench_pager_chrome(
                                ui,
                                panel_rect,
                                36.0,
                                &PawTab::CORE_PRESET,
                                &pages,
                                None,
                                true,
                                false,
                                1.0,
                                &mut out,
                            );
                        });
                },
            );
            out
        };

        // 首帧初始化在 Music，随后切至 Focus 触发弹簧滑动与速度拉伸
        let _ = run_dock(&mut panel);
        panel.active_tab = PawTab::Focus;
        let first_glide = run_dock(&mut panel);
        assert!(first_glide.animating, "液态玻璃底部透镜切页时应触发弹簧平滑滑动");

        let mut settled = false;
        for _ in 0..160 {
            let o = run_dock(&mut panel);
            if !o.animating {
                settled = true;
                break;
            }
        }
        assert!(settled, "液态玻璃底部透镜落定后必须收敛至静止 0% CPU");
    }

    #[test]
    fn dock_omits_active_indicator_dot_and_stock_detail_header_omits_back_pill() {
        use crate::assist::stock_watch::{Market, SecurityId};
        use crate::config::DesktopSkinPreset;
        use chrono::TimeZone;

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let pages = build_visual_pages(&PawTab::CORE_PRESET, None, PawTab::Music);
        let panel_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 180.0));
        // dock_cy = bottom - 13.5, cell_rect.bottom = bottom - 4.0; removed dot lived at bottom - 5.6..5.7
        let dock_bottom_band = Rect::from_min_max(
            Pos2::new(0.0, panel_rect.bottom() - 6.8),
            Pos2::new(panel_rect.right(), panel_rect.bottom()),
        );

        for preset in [DesktopSkinPreset::LiquidGlass, DesktopSkinPreset::WarmPorcelain, DesktopSkinPreset::ClassicBlack] {
            let skin = DesktopSkinPalette::resolve(preset, 600, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            let mut panel = PawPanelState::default();
            panel.active_tab = PawTab::Music;
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(panel_rect),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let _ = panel.render_workbench_pager_chrome(
                                ui,
                                panel_rect,
                                36.0,
                                &PawTab::CORE_PRESET,
                                &pages,
                                None,
                                true,
                                true,
                                1.0,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            );
            let has_active_dot = full.shapes.iter().any(|entry| {
                matches!(
                    &entry.shape,
                    egui::Shape::Circle(c)
                        if c.fill == skin.caramel
                            && c.radius <= 2.2
                            && dock_bottom_band.contains(c.center)
                )
            });
            assert!(
                !has_active_dot,
                "{preset:?} 底部 Dock 选中图标下方不得绘制圆形指示点"
            );
        }

        // Verify StockSubview::Detail omits "← 返回" in workbench header, while Add keeps it
        let mut settings = Settings {
            paw_reduce_motion: true,
            ..Default::default()
        };
        settings.stock_watch.enabled = true;
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let media = MediaSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
        let now = chrono::Local.with_ymd_and_hms(2026, 11, 26, 14, 30, 0).unwrap();
        let mut panel = PawPanelState::default();
        panel.active_tab = PawTab::Stock;

        let render_stock_hdr = |panel: &mut PawPanelState, daily: &mut DailyState| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let mut body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &service,
                                recent_otps: &[],
                                media: Some(&media),
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            panel.render_workbench_header(
                                ui,
                                &PawTab::ALL,
                                &mut body,
                                &style,
                                true,
                                false,
                                &mut false,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            )
        };
        let has_text = |out: &egui::FullOutput, label: &str| {
            out.shapes.iter().any(|entry| {
                matches!(&entry.shape, egui::Shape::Text(text) if text.galley.text() == label)
            })
        };

        panel.stock_state.subview =
            stock_tab::StockSubview::Detail(SecurityId::new(Market::Sz, "300308"));
        let detail_hdr = render_stock_hdr(&mut panel, &mut daily);
        assert!(has_text(&detail_hdr, "个股详情"));
        assert!(
            !has_text(&detail_hdr, "← 返回"),
            "个股详情页顶栏右上角不得再绘制「← 返回」胶囊"
        );

        panel.stock_state.subview = stock_tab::StockSubview::Add;
        let add_hdr = render_stock_hdr(&mut panel, &mut daily);
        assert!(has_text(&add_hdr, "添加自选"));
        assert!(
            has_text(&add_hdr, "← 返回"),
            "添加自选子页仍需保留顶栏返回入口"
        );
    }

    #[test]
    fn renamed_headers_stock_status_pill_and_dock_mist_blue_highlight_render_cleanly() {
        use crate::assist::stock_watch::{StockStateSnapshot, TradingSession};
        use crate::config::DesktopSkinPreset;
        use chrono::TimeZone;
        use std::sync::Arc;

        fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
            match shape {
                egui::Shape::Vec(v) => {
                    for item in v {
                        flatten(item, out);
                    }
                }
                other => out.push(other),
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut settings = Settings {
            paw_reduce_motion: true,
            weather_enabled: true,
            ..Default::default()
        };
        settings.stock_watch.enabled = true;
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let media = MediaSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
        let now = chrono::Local.with_ymd_and_hms(2026, 11, 28, 20, 54, 0).unwrap();
        let mut panel = PawPanelState::default();

        let render_hdr = |panel: &mut PawPanelState, daily: &mut DailyState| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let mut body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &service,
                                recent_otps: &[],
                                media: Some(&media),
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            panel.render_workbench_header(
                                ui,
                                &PawTab::ALL,
                                &mut body,
                                &style,
                                true,
                                false,
                                &mut false,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            )
        };
        let find_text_rect = |out: &egui::FullOutput, label: &str| -> Option<Rect> {
            let mut flat = Vec::new();
            for entry in &out.shapes {
                flatten(&entry.shape, &mut flat);
            }
            flat.into_iter().find_map(|shape| match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.visual_bounding_rect())
                }
                _ => None,
            })
        };

        // 1. Verify all 4 renamed titles
        for (tab, expected, legacy) in [
            (PawTab::Focus, "专注", "番茄专注"),
            (PawTab::Weather, "天气", "当地天气"),
            (PawTab::Mail, "邮箱", "守护邮箱"),
            (PawTab::Stock, "今日行情", "股市行情"),
        ] {
            panel.active_tab = tab;
            panel.weather_solar_open = false;
            panel.stock_state.subview = stock_tab::StockSubview::Home;
            let out = render_hdr(&mut panel, &mut daily);
            assert!(
                find_text_rect(&out, expected).is_some(),
                "{tab:?} 顶栏应渲染重命名后的标题「{expected}」"
            );
            assert!(
                find_text_rect(&out, legacy).is_none(),
                "{tab:?} 顶栏不得残留旧标题「{legacy}」"
            );
        }

        // 2. Verify header market status pill ("休市" / "交易中" / "连接异常") renders cleanly without colliding with date
        panel.active_tab = PawTab::Stock;
        panel.stock_state.subview = stock_tab::StockSubview::Home;

        panel.stock_snapshot = None;
        let closed_out = render_hdr(&mut panel, &mut daily);
        let title_r = find_text_rect(&closed_out, "今日行情").expect("应渲染「今日行情」");
        let closed_r = find_text_rect(&closed_out, "休市").expect("休市态应渲染「休市」状态徽章");
        let date_r = find_text_rect(&closed_out, "11月28日 周六").expect("应渲染日期");
        assert!(
            closed_r.left() > title_r.right() && closed_r.right() < date_r.left(),
            "「休市」状态徽章应位于标题与日期之间且零重叠: title={title_r:?} pill={closed_r:?} date={date_r:?}"
        );

        panel.stock_snapshot = Some(Arc::new(StockStateSnapshot {
            session: TradingSession::Morning,
            ..Default::default()
        }));
        let live_out = render_hdr(&mut panel, &mut daily);
        let live_r = find_text_rect(&live_out, "交易中").expect("盘中态应渲染「交易中」状态徽章");
        let live_date_r = find_text_rect(&live_out, "11月28日 周六").expect("应渲染日期");
        assert!(
            live_r.left() > title_r.right() && live_r.right() < live_date_r.left(),
            "「交易中」状态徽章不得与标题或日期重叠: pill={live_r:?} date={live_date_r:?}"
        );

        panel.stock_snapshot = Some(Arc::new(StockStateSnapshot {
            session: TradingSession::Morning,
            last_error: Some("timeout".into()),
            ..Default::default()
        }));
        let err_out = render_hdr(&mut panel, &mut daily);
        let err_r = find_text_rect(&err_out, "连接异常").expect("异常态应渲染「连接异常」告警徽章");
        let err_date_r = find_text_rect(&err_out, "11月28日 周六").expect("应渲染日期");
        assert!(
            err_r.left() > title_r.right() && err_r.right() < err_date_r.left(),
            "「连接异常」告警徽章不得与标题或日期重叠: pill={err_r:?} date={err_date_r:?}"
        );

        // 3. Verify active Dock cell renders a distinct mist-blue highlight pill on both light & dark skins
        //    with fully opaque >= 1px border (zero corner-seam white-halo artifacts).
        let pages = build_visual_pages(&PawTab::ALL, None, PawTab::Stock);
        let panel_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(419.0, 180.0));
        for preset in [
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::MistMica,
            DesktopSkinPreset::SakuraMist,
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::MochaNight,
            DesktopSkinPreset::FluidCloud,
        ] {
            let skin = DesktopSkinPalette::resolve(preset, 600, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            let (expected_bg, expected_border, _) = dock_active_pill_style(&skin);
            assert_eq!(
                expected_bg.a(),
                255,
                "{preset:?} 非液态玻璃激活态 Dock 底色必须完全不透明以杜绝深色磨砂过曝发白"
            );
            assert_eq!(expected_border.a(), 255, "{preset:?} 激活态 Dock 描边必须完全不透明");
            assert_ne!(
                expected_bg, skin.surface,
                "{preset:?} 激活态 Dock 高亮底色必须明显区别于面板底色"
            );
            if !skin.is_dark {
                assert_eq!(expected_bg, Color32::from_rgb(228, 240, 250));
                assert_ne!(expected_bg, skin.selected_pill);
            }

            let mut dock_panel = PawPanelState::default();
            dock_panel.active_tab = PawTab::Stock;
            let dock_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(panel_rect),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let _ = dock_panel.render_workbench_pager_chrome(
                                ui,
                                panel_rect,
                                36.0,
                                &PawTab::ALL,
                                &pages,
                                None,
                                true,
                                true,
                                1.0,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            );
            let mut flat = Vec::new();
            for entry in &dock_out.shapes {
                flatten(&entry.shape, &mut flat);
            }
            let has_bg = flat.iter().any(|shape| {
                matches!(
                    shape,
                    egui::Shape::Rect(r)
                        if r.fill == expected_bg
                            && r.rect.height() >= 18.0
                            && r.rect.height() <= 21.0
                            && r.rect.center().y > panel_rect.bottom() - 22.0
                )
            });
            let has_opaque_border = flat.iter().any(|shape| {
                matches!(
                    shape,
                    egui::Shape::Rect(r)
                        if r.stroke.width >= 0.99
                            && r.stroke.color == expected_border
                            && r.stroke.color.a() == 255
                            && r.rect.height() >= 18.0
                            && r.rect.height() <= 21.0
                            && r.rect.center().y > panel_rect.bottom() - 22.0
                )
            });
            assert!(has_bg, "{preset:?} 底部 Dock 当前激活项应绘制雾蓝高亮底色");
            assert!(
                has_opaque_border,
                "{preset:?} 底部 Dock 当前激活项应绘制 >=1px 完全不透明雾蓝内描边"
            );
        }
    }

    #[test]
    fn todo_header_renders_progress_beside_title_only_when_tasks_exist() {
        use crate::config::TodoItem;
        use chrono::TimeZone;

        fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
            match shape {
                egui::Shape::Vec(v) => {
                    for item in v {
                        flatten(item, out);
                    }
                }
                other => out.push(other),
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_reduce_motion: true,
            ..Default::default()
        };
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let media = MediaSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let weather = WeatherPairSnapshot::default();
        let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
        // 2026-11-28 is Saturday (weekday bit 5)
        let now = chrono::Local.with_ymd_and_hms(2026, 11, 28, 21, 43, 0).unwrap();
        let today_str = now.date_naive().to_string();
        let mut panel = PawPanelState::default();
        panel.active_tab = PawTab::Todo;

        let render_todo_hdr = |panel: &mut PawPanelState, daily: &mut DailyState| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let mut body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &service,
                                recent_otps: &[],
                                media: Some(&media),
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            panel.render_workbench_header(
                                ui,
                                &PawTab::ALL,
                                &mut body,
                                &style,
                                true,
                                false,
                                &mut false,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            )
        };
        let find_text_rect = |out: &egui::FullOutput, label: &str| -> Option<Rect> {
            let mut flat = Vec::new();
            for entry in &out.shapes {
                flatten(&entry.shape, &mut flat);
            }
            flat.into_iter().find_map(|shape| match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.visual_bounding_rect())
                }
                _ => None,
            })
        };
        let has_prefix = |out: &egui::FullOutput, prefix: &str| -> bool {
            let mut flat = Vec::new();
            for entry in &out.shapes {
                flatten(&entry.shape, &mut flat);
            }
            flat.into_iter().any(|shape| match shape {
                egui::Shape::Text(text) => text.galley.text().starts_with(prefix),
                _ => false,
            })
        };

        // 0 tasks -> omit progress text beside "待办清单"
        let mut empty_daily = DailyState::default();
        let empty_out = render_todo_hdr(&mut panel, &mut empty_daily);
        assert!(find_text_rect(&empty_out, "待办清单").is_some());
        assert!(
            !has_prefix(&empty_out, "已完成"),
            "今日无待办任务时，顶栏「待办清单」右侧不得显示进度文本"
        );

        // 3 tasks scheduled today (1 done) + 1 weekday-only task (not scheduled on Saturday)
        let mut daily = DailyState::default();
        let mut t1 = TodoItem::new("写周报".into(), 0);
        t1.toggle(&today_str);
        let t2 = TodoItem::new("买猫粮".into(), 0);
        let t3 = TodoItem::new("每日喝水打卡".into(), 0b0111_1111);
        let t_weekday_only = TodoItem::new("周一例会".into(), 0b0000_0001);
        daily.todos = vec![t1, t2, t3, t_weekday_only];

        let active_out = render_todo_hdr(&mut panel, &mut daily);
        let title_r = find_text_rect(&active_out, "待办清单").expect("应渲染「待办清单」");
        let prog_r = find_text_rect(&active_out, "已完成 1/3")
            .expect("3 项待办完成 1 项时应在标题右侧渲染「已完成 1/3」");
        let date_r = find_text_rect(&active_out, "11月28日 周六").expect("应渲染日期");
        assert!(
            prog_r.left() > title_r.right() && prog_r.right() < date_r.left(),
            "「已完成 1/3」应位于「待办清单」与日期之间且零重叠: title={title_r:?} prog={prog_r:?} date={date_r:?}"
        );
    }

    #[test]
    fn ai_workbench_header_keeps_14_tabs_hides_pill_when_disabled_and_switches_subtab_when_enabled() {
        use chrono::TimeZone;

        fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
            match shape {
                egui::Shape::Vec(v) => {
                    for item in v {
                        flatten(item, out);
                    }
                }
                other => out.push(other),
            }
        }

        assert_eq!(PawTab::ALL.len(), 15, "AI 会话合并入 AI 页签，加上百宝袋小工具箱共维持 15 项");

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local.with_ymd_and_hms(2026, 11, 28, 21, 45, 0).unwrap();
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let media = MediaSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let weather = WeatherPairSnapshot::default();
        let mut daily = DailyState::default();

        let render_ai_hdr = |panel: &mut PawPanelState,
                             settings: &Settings,
                             daily: &mut DailyState,
                             events: Vec<egui::Event>| {
            let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let mut body = PawPanelBodyData {
                                now,
                                settings,
                                daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &service,
                                recent_otps: &[],
                                media: Some(&media),
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            panel.render_workbench_header(
                                ui,
                                &PawTab::ALL,
                                &mut body,
                                &style,
                                true,
                                false,
                                &mut false,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            )
        };
        let find_text_rect = |out: &egui::FullOutput, label: &str| -> Option<Rect> {
            let mut flat = Vec::new();
            for entry in &out.shapes {
                flatten(&entry.shape, &mut flat);
            }
            flat.into_iter().find_map(|shape| match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.visual_bounding_rect())
                }
                _ => None,
            })
        };

        // 1. Default disabled state -> title stays "AI 额度", no "会话" pill, effective subtab = Quota
        let mut settings = Settings {
            paw_reduce_motion: true,
            ..Default::default()
        };
        let mut panel = PawPanelState::default();
        panel.active_tab = PawTab::AiQuota;
        assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Quota);
        let out_off = render_ai_hdr(&mut panel, &settings, &mut daily, vec![]);
        assert!(find_text_rect(&out_off, "AI 额度").is_some());
        assert!(find_text_rect(&out_off, "会话").is_none());

        // 2. Enabled ai-sessions with ai-quota disabled -> auto-selects Sessions, shows "AI" + "会话" | "额度"
        settings.ai_sessions.enabled = true;
        settings.ai_quota.enabled = false;
        assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Sessions);
        let out_on = render_ai_hdr(&mut panel, &settings, &mut daily, vec![]);
        let title_r = find_text_rect(&out_on, "AI").expect("启用 AI 会话时顶栏标题应为「AI」");
        let sess_r = find_text_rect(&out_on, "会话").expect("应渲染「会话」分段");
        let quota_r = find_text_rect(&out_on, "额度").expect("应渲染「额度」分段");
        assert!(
            sess_r.left() > title_r.right() && quota_r.left() > sess_r.right(),
            "「会话 | 额度」分段胶囊应位于标题「AI」右侧且不重叠"
        );

        // 3. Clicking "额度" persists user choice
        let click_pos = quota_r.center();
        for pressed in [true, false] {
            let _ = render_ai_hdr(
                &mut panel,
                &settings,
                &mut daily,
                vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(panel.ai_subtab, AiSubTab::Quota);
        assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Quota);
    }

    #[test]
    fn effective_ai_subtab_defaults_to_sessions_when_zero_quota_accounts_and_respects_manual_choice() {
        let mut settings = Settings::default();
        crate::app::plugins::set_plugin_enabled_in_settings(&mut settings, "ai-sessions", true);
        crate::app::plugins::set_plugin_enabled_in_settings(&mut settings, "ai-quota", true);
        assert!(settings.ai_quota.accounts.is_empty());

        let mut panel = PawPanelState::default();
        // Zero quota accounts + active AI Sessions -> defaults directly to Sessions
        assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Sessions);

        // Once quota has at least one account and user hasn't chosen, respects panel.ai_subtab (default Quota)
        settings
            .ai_quota
            .accounts
            .push(crate::assist::ai_quota::AiAccount::default());
        assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Quota);

        // If user explicitly chooses Quota even with 0 accounts, honor user choice
        settings.ai_quota.accounts.clear();
        panel.ai_subtab = AiSubTab::Quota;
        panel.ai_subtab_user_chosen = true;
        assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Quota);
    }

    #[test]
    fn toolbox_headers_render_single_contextual_action_and_keep_clock_centered() {
        use crate::assist::toolbox_data::{AnniversaryKind, ToolboxTool};
        use chrono::TimeZone;

        fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
            match shape {
                egui::Shape::Vec(v) => {
                    for item in v {
                        flatten(item, out);
                    }
                }
                other => out.push(other),
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_reduce_motion: true,
            paw_treasure_bag_events: true,
            ..Default::default()
        };
        let bag = PawBagSummary {
            icon: PawBagIcon::Water,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: vec![PawBagPendingItem {
                key: "water".into(),
                icon: PawBagIcon::Water,
                title: "饮水提醒".into(),
                summary: String::new(),
                action_label: "喝一杯".into(),
                action: PawBagAction::DrinkWater,
                reminder_id: Some("water".into()),
                can_snooze_bubble: false,
            }],
        };
        let media = MediaSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let weather = WeatherPairSnapshot::default();
        let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
        let now = chrono::Local
            .with_ymd_and_hms(2026, 12, 1, 14, 21, 0)
            .single()
            .unwrap();
        let mut daily = DailyState::default();

        let render_hdr = |panel: &mut PawPanelState,
                          daily: &mut DailyState,
                          events: Vec<egui::Event>|
         -> egui::FullOutput {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let mut body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &service,
                                recent_otps: &[],
                                media: Some(&media),
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            panel.render_workbench_header(
                                ui,
                                &PawTab::ALL,
                                &mut body,
                                &style,
                                true,
                                false,
                                &mut false,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            )
        };
        let collect_texts = |out: &egui::FullOutput| -> Vec<(String, Rect, f32)> {
            let mut flat = Vec::new();
            for entry in &out.shapes {
                flatten(&entry.shape, &mut flat);
            }
            flat.into_iter()
                .filter_map(|s| match s {
                    egui::Shape::Text(t) if t.fallback_color != Color32::TRANSPARENT => {
                        let base_y = t.pos.y + galley_baseline_y(&t.galley);
                        Some((
                            t.galley.text().to_string(),
                            t.visual_bounding_rect(),
                            base_y,
                        ))
                    }
                    _ => None,
                })
                .collect()
        };

        let mut ref_panel = PawPanelState::default();
        ref_panel.active_tab = PawTab::Music;
        let ref_texts = collect_texts(&render_hdr(&mut ref_panel, &mut daily, vec![]));
        let (ref_date, ref_date_base) = ref_texts
            .iter()
            .find_map(|(t, r, b)| (t == "12月1日 周二").then_some((*r, *b)))
            .expect("参考页应渲染日期");
        let (ref_time, ref_time_base) = ref_texts
            .iter()
            .find_map(|(t, r, b)| (t == "14:21").then_some((*r, *b)))
            .expect("参考页应渲染时间");

        let mut panel = PawPanelState::default();
        panel.active_tab = PawTab::Toolbox;
        panel.toolbox_state.store_loaded = true;
        panel.toolbox_state.stopwatch.start_or_pause();
        panel.toolbox_state.stopwatch.record_lap();
        panel
            .toolbox_state
            .set_pinned_in_capsule(ToolboxTool::Salary, true);

        let subpage_cases: [(
            &str,
            bool,
            Option<&str>,
            fn(&mut toolbox_tab::ToolboxUiState),
        ); 11] = [
            ("小工具", false, Some("插件管理"), |tb| tb.return_launcher()),
            ("插件管理", true, None, |tb| tb.open_plugin_manager()),
            ("应用音量", true, Some("规则"), |tb| {
                tb.open_tool(ToolboxTool::Volume)
            }),
            ("调音规则", true, Some("完成"), |tb| {
                tb.open_tool(ToolboxTool::Volume);
                tb.volume_settings_open = true;
            }),
            ("秒表", true, Some("百宝袋显示"), |tb| {
                tb.open_tool(ToolboxTool::Stopwatch)
            }),
            ("便签", true, None, |tb| tb.open_tool(ToolboxTool::Notes)),
            ("纪念日", true, Some("百宝袋显示"), |tb| {
                tb.open_tool(ToolboxTool::Anniversary)
            }),
            ("新增纪念日", true, Some("百宝袋显示"), |tb| {
                tb.open_tool(ToolboxTool::Anniversary);
                tb.anniversary_composer = Some(toolbox_tab::AnniversaryDraft {
                    editing_id: None,
                    title: String::new(),
                    date: "2026-12-01".into(),
                    repeat_yearly: true,
                    kind: AnniversaryKind::Love,
                    error: None,
                });
            }),
            ("每秒收入", true, Some("百宝袋显示"), |tb| {
                tb.open_tool(ToolboxTool::Salary)
            }),
            ("薪资设置", true, Some("百宝袋显示"), |tb| {
                tb.open_tool(ToolboxTool::Salary);
                tb.salary_settings_open = true;
            }),
            ("敲木鱼", true, Some("百宝袋显示"), |tb| {
                tb.open_tool(ToolboxTool::Muyu);
                tb.muyu_auto_enabled = true;
            }),
        ];

        let forbidden_hdr_pills = [
            "挂胶囊",
            "已挂胶囊",
            "胶囊常驻",
            "改薪",
            "自动敲",
            "停自动",
            "复制",
            "+ 新建",
            "+ 添加",
            "列表",
            "扩展中心",
        ];

        for (expected_title, expect_back, expected_right_action, setup) in subpage_cases {
            setup(&mut panel.toolbox_state);
            let texts = collect_texts(&render_hdr(&mut panel, &mut daily, vec![]));
            let (date_r, date_base) = texts
                .iter()
                .find_map(|(t, r, b)| (t == "12月1日 周二").then_some((*r, *b)))
                .unwrap_or_else(|| panic!("「{expected_title}」顶栏日期不应被挤没: {texts:?}"));
            let (time_r, time_base) = texts
                .iter()
                .find_map(|(t, r, b)| (t == "14:21").then_some((*r, *b)))
                .unwrap_or_else(|| panic!("「{expected_title}」顶栏时钟不应被挤歪: {texts:?}"));

            assert!(
                texts
                    .iter()
                    .any(|(t, r, _)| t == expected_title && r.right() <= date_r.left()),
                "Toolbox 顶栏左侧应渲染标题「{expected_title}」且不与日期重叠，实际 {texts:?}"
            );
            assert_eq!(
                texts.iter().any(|(t, _, _)| t == "←"),
                expect_back,
                "Toolbox 子页「{expected_title}」左侧返回按钮状态不符"
            );

            let right_texts: Vec<&str> = texts
                .iter()
                .filter(|(_, r, _)| r.left() >= time_r.right())
                .map(|(t, _, _)| t.as_str())
                .collect();
            match expected_right_action {
                Some(action) => {
                    assert_eq!(
                        right_texts,
                        vec![action],
                        "Toolbox 子页「{expected_title}」顶栏右侧应仅展示单一动作「{action}」，实际 {right_texts:?}"
                    );
                }
                None => {
                    assert!(
                        right_texts.is_empty(),
                        "Toolbox 子页「{expected_title}」顶栏右侧不应渲染多余操作胶囊，实际 {right_texts:?}"
                    );
                }
            }

            for bad in forbidden_hdr_pills {
                assert!(
                    !texts.iter().any(|(t, _, _)| t == bad),
                    "Toolbox 顶栏「{expected_title}」不得再挤占展示操作胶囊「{bad}」: {texts:?}"
                );
            }

            assert!(
                (date_r.left() - ref_date.left()).abs() < 0.5
                    && (time_r.left() - ref_time.left()).abs() < 0.5
                    && (date_base - ref_date_base).abs() < 0.05
                    && (time_base - ref_time_base).abs() < 0.05,
                "「{expected_title}」顶栏日期与时钟必须保持居中零偏移且基线一致: date={date_r:?}({date_base}) vs {ref_date:?}({ref_date_base}), time={time_r:?}({time_base}) vs {ref_time:?}({ref_time_base})"
            );
        }

        // Verify clicking right-side contextual actions works end-to-end
        let click_at = |panel: &mut PawPanelState, daily: &mut DailyState, pos: Pos2| {
            for pressed in [true, false] {
                let _ = render_hdr(
                    panel,
                    daily,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };

        // 1. Launcher 「插件管理」 -> ManagePlugins
        panel.toolbox_state.return_launcher();
        let launcher_texts = collect_texts(&render_hdr(&mut panel, &mut daily, vec![]));
        let pm_rect = launcher_texts
            .iter()
            .find(|(t, _, _)| t == "插件管理")
            .expect("小工具首页应渲染「插件管理」")
            .1;
        click_at(&mut panel, &mut daily, pm_rect.center());
        assert_eq!(
            panel.toolbox_state.subview,
            toolbox_tab::ToolboxSubview::ManagePlugins
        );

        // 2. Volume 「规则」 -> toggles volume_settings_open to true («完成»)
        panel.toolbox_state.open_tool(ToolboxTool::Volume);
        let vol_texts = collect_texts(&render_hdr(&mut panel, &mut daily, vec![]));
        let rules_rect = vol_texts
            .iter()
            .find(|(t, _, _)| t == "规则")
            .expect("应用音量页应渲染「规则」")
            .1;
        click_at(&mut panel, &mut daily, rules_rect.center());
        assert!(panel.toolbox_state.volume_settings_open);

        // 3. Salary 「百宝袋显示」 -> toggles is_pinned_in_capsule
        panel.toolbox_state.open_tool(ToolboxTool::Salary);
        assert!(panel
            .toolbox_state
            .is_pinned_in_capsule(ToolboxTool::Salary));
        let sal_texts = collect_texts(&render_hdr(&mut panel, &mut daily, vec![]));
        let pin_rect = sal_texts
            .iter()
            .find(|(t, _, _)| t == "百宝袋显示")
            .expect("每秒收入页应渲染「百宝袋显示」")
            .1;
        click_at(&mut panel, &mut daily, pin_rect.center());
        assert!(!panel
            .toolbox_state
            .is_pinned_in_capsule(ToolboxTool::Salary));
    }
}
