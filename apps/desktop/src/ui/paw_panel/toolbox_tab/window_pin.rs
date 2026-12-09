//! 子工具 ⑧：窗口图钉（任意窗口置顶、透明度细轨调节、鼠标穿透防护、一键恢复与全局快捷键设置）。

use super::super::assistant_tabs::{fit_single_line_galley, mix_tint};
use super::super::*;
use super::capsule::{CapsuleToolboxPill, CapsuleToolboxTone};
use super::icons::{paint_window_pin_app_icon, paint_window_pin_capsule_glyph};
use super::ios_ui::{
    ios_divider_color, ios_group_fill, ios_mini_switch, own_panel_wheel_in_rect,
    paint_ios_group_card, paint_ios_inset_divider, toolbox_action_chip, toolbox_pill_btn,
    IOS_GREEN, IOS_ORANGE,
};
use super::registry::{HeaderRightAction, LauncherBadge, ToolboxToolModule};
use super::volume::resolve_app_icon_texture;
use super::ToolboxUiState;
use crate::assist::screenshot::hotkey::capture_hotkey_from_egui;
use crate::assist::toolbox_data::ToolboxTool;
use crate::assist::window_pin::{
    ManagedWindowEntry, WindowPinCommand, DEFAULT_WINDOW_PIN_HOTKEY, MAX_WINDOW_OPACITY_PCT,
    MIN_WINDOW_OPACITY_PCT,
};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};
use chrono::{DateTime, Local};
use std::f32::consts::TAU;

const PIN_VIOLET_RGB: [u8; 3] = [0x7C, 0x3A, 0xED];
const PIN_VIOLET: Color32 = Color32::from_rgb(0x7C, 0x3A, 0xED);
const PIN_VIOLET_DARK: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);
const PIN_VIOLET_SOFT_LIGHT: Color32 = Color32::from_rgb(0xF2, 0xEC, 0xFF);
const PIN_VIOLET_RIM_LIGHT: Color32 = Color32::from_rgb(0xDC, 0xCD, 0xFF);

pub(super) struct WindowPinTool;

impl ToolboxToolModule for WindowPinTool {
    fn tool(&self) -> ToolboxTool {
        ToolboxTool::WindowPin
    }

    fn header_title(&self, state: &ToolboxUiState) -> &'static str {
        if state.window_pin_settings_open {
            "图钉设置"
        } else {
            "窗口图钉"
        }
    }

    fn header_right_action(&self, state: &ToolboxUiState) -> HeaderRightAction {
        let open = state.window_pin_settings_open;
        HeaderRightAction::Pill {
            id: "hdr_tb_window_pin_cfg",
            label: if open { "完成" } else { "设置" },
            min_label: Some("设置"),
            selected: open,
        }
    }

    fn on_header_right_click(&self, state: &mut ToolboxUiState) {
        state.recording_window_pin_hotkey = false;
        state.window_pin_settings_open = !state.window_pin_settings_open;
    }

    fn has_active_submode(&self, state: &ToolboxUiState) -> bool {
        state.window_pin_settings_open
    }

    fn step_back(&self, state: &mut ToolboxUiState) -> bool {
        if state.recording_window_pin_hotkey {
            state.recording_window_pin_hotkey = false;
            return true;
        }
        if state.window_pin_settings_open {
            state.window_pin_settings_open = false;
            true
        } else {
            false
        }
    }

    fn on_leave(&self, state: &mut ToolboxUiState) {
        state.recording_window_pin_hotkey = false;
        state.window_pin_settings_open = false;
    }

    fn on_uninstall(&self, state: &mut ToolboxUiState) {
        state.recording_window_pin_hotkey = false;
        state.window_pin_settings_open = false;
        state.window_pin_selected_hwnd = None;
    }

    fn launcher_badge(&self, state: &ToolboxUiState, _settings: &Settings) -> LauncherBadge {
        let snap = &state.window_pin_snapshot;
        if snap.pinned_count > 0 {
            LauncherBadge::Count(snap.pinned_count)
        } else if snap.modified_count > 0 {
            LauncherBadge::Dot(PIN_VIOLET)
        } else {
            LauncherBadge::None
        }
    }

    fn launcher_caption(&self, state: &ToolboxUiState) -> Option<String> {
        let snap = &state.window_pin_snapshot;
        if snap.click_through_count > 0 {
            Some(format!("{} 穿透", snap.click_through_count))
        } else if snap.pinned_count > 0 {
            Some(format!("{} 置顶", snap.pinned_count))
        } else {
            None
        }
    }

    fn capsule_priority(&self) -> u8 {
        28
    }

    fn capsule_pill(
        &self,
        state: &ToolboxUiState,
        _now: DateTime<Local>,
    ) -> Option<CapsuleToolboxPill> {
        if !state.window_pin_show_in_capsule {
            return None;
        }
        let snap = &state.window_pin_snapshot;
        if snap.click_through_count > 0 {
            Some(CapsuleToolboxPill {
                tool: ToolboxTool::WindowPin,
                text: format!("穿透 {}", snap.click_through_count),
                tone: CapsuleToolboxTone::Amber,
            })
        } else if snap.pinned_count > 0 {
            Some(CapsuleToolboxPill {
                tool: ToolboxTool::WindowPin,
                text: format!("置顶 {}", snap.pinned_count),
                tone: CapsuleToolboxTone::Custom(PIN_VIOLET_RGB),
            })
        } else if snap.modified_count > 0 {
            Some(CapsuleToolboxPill {
                tool: ToolboxTool::WindowPin,
                text: format!("透明 {}", snap.modified_count),
                tone: CapsuleToolboxTone::Custom(PIN_VIOLET_RGB),
            })
        } else {
            None
        }
    }

    fn paint_capsule_glyph(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        color: Color32,
        s: f32,
    ) {
        paint_window_pin_capsule_glyph(painter, center, size, color, s);
    }

    fn paint_app_icon(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        skin: &DesktopSkinPalette,
        hovered: bool,
        dimmed: bool,
        s: f32,
    ) {
        paint_window_pin_app_icon(painter, rect, skin, hovered, dimmed, s);
    }

    fn render_body(
        &self,
        state: &mut ToolboxUiState,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        _accent: Color32,
        skin: &DesktopSkinPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) -> bool {
        if state.window_pin_settings_open {
            render_window_pin_settings(state, ui, body, skin, s, out)
        } else {
            render_window_pin_main(state, ui, body, skin, s, out);
            false
        }
    }
}

fn format_window_subtitle(entry: &ManagedWindowEntry, display_title: &str) -> String {
    let raw_app = entry.app_name.trim();
    let mut parts: Vec<String> = Vec::with_capacity(3);
    if raw_app.eq_ignore_ascii_case("explorer") {
        parts.push("文件资源管理器 · explorer".to_string());
    } else if !raw_app.is_empty() && !raw_app.eq_ignore_ascii_case(display_title) {
        parts.push(raw_app.to_string());
    }
    if entry.is_foreground {
        parts.push("当前".to_string());
    }
    if entry.click_through {
        parts.push("穿透".to_string());
    } else if entry.opacity_pct < MAX_WINDOW_OPACITY_PCT {
        parts.push(format!("{}%", entry.opacity_pct));
    }
    if parts.is_empty() {
        if !raw_app.is_empty() {
            raw_app.to_string()
        } else {
            format!("PID {}", entry.pid)
        }
    } else {
        parts.join(" · ")
    }
}

fn entry_is_modified(entry: &ManagedWindowEntry) -> bool {
    entry.modified_by_pawkit
        || entry.pinned
        || entry.opacity_pct < MAX_WINDOW_OPACITY_PCT
        || entry.click_through
}

fn render_window_pin_main(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    body: &PawPanelBodyData<'_>,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) {
    let snap = state.window_pin_snapshot.clone();
    let cfg = &body.settings.toolbox.window_pin;
    let total_w = ui.available_width().max(220.0 * s);

    if let Some(sel) = state.window_pin_selected_hwnd {
        if !snap.windows.iter().any(|w| w.hwnd == sel) {
            state.window_pin_selected_hwnd = None;
        }
    }

    ui.spacing_mut().item_spacing.y = 0.0;

    // 1. 顶部轻量化浮动操作条（左：紫韵主按钮 + 内嵌快捷键键帽 / 全部恢复；右：轻量刷新）
    let bar_h = 23.0 * s;
    let (bar_r, _) = ui.allocate_exact_size(Vec2::new(total_w, bar_h), Sense::hover());

    let fg_entry = snap.windows.iter().find(|w| w.is_foreground);
    let fg_pinned = fg_entry.is_some_and(|w| w.pinned);
    let base_label = if fg_pinned {
        "取消置顶当前"
    } else {
        "置顶当前窗口"
    };
    let hk_trimmed = cfg.hotkey.trim();
    let show_hk_cap = cfg.hotkey_enabled && !hk_trimmed.is_empty() && total_w >= 280.0 * s;

    let mut open_conflict_settings = false;
    let mut left_cmd: Option<WindowPinCommand> = None;
    let mut right_cmd: Option<WindowPinCommand> = None;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar_r), |ui| {
        split_row(
            ui,
            bar_r.height(),
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0 * s;
                if paint_pin_primary_cta(
                    ui,
                    base_label,
                    show_hk_cap.then_some(hk_trimmed),
                    skin,
                    s,
                )
                .clicked()
                {
                    left_cmd = Some(WindowPinCommand::ToggleForegroundPin { fallback_hwnd: 0 });
                }
                if snap.modified_count > 0 {
                    if paint_tinted_action_chip(ui, "全部恢复", IOS_ORANGE, skin, s).clicked() {
                        left_cmd = Some(WindowPinCommand::RestoreAll);
                    }
                } else if state
                    .window_pin_hotkey_conflict
                    .as_deref()
                    .is_some_and(|c| !c.is_empty() && total_w >= 332.0 * s)
                    && paint_tinted_action_chip(ui, "热键冲突", IOS_ORANGE, skin, s).clicked()
                {
                    open_conflict_settings = true;
                }
            },
            |ui| {
                if paint_refresh_ghost_btn(ui, skin, s).clicked() {
                    right_cmd = Some(WindowPinCommand::RefreshNow);
                }
            },
        );
    });
    if let Some(cmd) = left_cmd {
        out.commands.push(StageCommand::WindowPinAction(cmd));
    }
    if let Some(cmd) = right_cmd {
        out.commands.push(StageCommand::WindowPinAction(cmd));
    }
    if open_conflict_settings {
        state.window_pin_settings_open = true;
        state.recording_window_pin_hotkey = true;
    }

    ui.add_space(4.0 * s);

    // 2. 主双栏分组卡片（左：紧凑 3 排滚动窗口列表；右：选中窗口透明度与鼠标穿透详情）
    let card_h = ui.available_height().max(84.0 * s);
    let (card_r, _) = ui.allocate_exact_size(Vec2::new(total_w, card_h), Sense::hover());
    own_panel_wheel_in_rect(ui, card_r);
    paint_ios_group_card(ui.painter(), card_r, 9.5 * s, skin, s);

    if snap.windows.is_empty() {
        let hk_hint = if cfg.hotkey_enabled && !hk_trimmed.is_empty() {
            hk_trimmed
        } else {
            DEFAULT_WINDOW_PIN_HOTKEY
        };
        let tip = format!("按 {hk_hint} 或点击上方按钮，即可置顶任意窗口并调透明度");
        let mut job = LayoutJob::single_section(
            tip,
            TextFormat::simple(
                tfont(Surface::Panel, TypeRole::Caption, s),
                skin.text_muted,
            ),
        );
        job.wrap.max_width = (card_r.width() - 24.0 * s).max(120.0 * s);
        job.wrap.max_rows = 2;
        job.halign = egui::Align::Center;
        let g = ui.painter().layout_job(job);
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                card_r.center().x - g.size().x * 0.5,
                card_r.center().y - g.mesh_bounds.center().y,
            ),
            g,
            skin.text_muted,
        );
        return;
    }

    let left_w = (card_r.width() * 0.515).round().clamp(112.0 * s, card_r.width() - 96.0 * s);
    let divider_x = card_r.left() + left_w;
    let v_div_col = if skin.is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 26)
    } else {
        ios_divider_color(skin)
    };
    ui.painter().line_segment(
        [
            Pos2::new(divider_x, card_r.top() + 7.5 * s),
            Pos2::new(divider_x, card_r.bottom() - 7.5 * s),
        ],
        Stroke::new(0.8_f32, v_div_col),
    );

    let left_rect = Rect::from_min_max(
        Pos2::new(card_r.left() + 4.0 * s, card_r.top() + 1.5 * s),
        Pos2::new(divider_x - 3.5 * s, card_r.bottom() - 1.5 * s),
    );
    let right_rect = Rect::from_min_max(
        Pos2::new(divider_x + 1.0 * s, card_r.top() + 1.5 * s),
        Pos2::new(card_r.right() - 2.0 * s, card_r.bottom() - 1.5 * s),
    );

    // 2a. 左侧窗口列表：精确按 3 排均分可视高度，保证标准面板高度下完整展示 3 排不截断
    let row_h = (left_rect.height() / 3.0).clamp(27.5 * s, 34.0 * s);
    let needs_scroll = snap.windows.len() > 3;
    let row_w = (left_rect.width() - if needs_scroll { 5.0 * s } else { 1.0 * s }).max(96.0 * s);
    let mut selected_hwnd = state.window_pin_selected_hwnd;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("paw_toolbox_window_pin_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .max_height(left_rect.height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let total_windows = snap.windows.len();
                for (idx, entry) in snap.windows.iter().enumerate() {
                    let is_selected = selected_hwnd == Some(entry.hwnd);
                    if render_window_pin_list_row(
                        ui,
                        entry,
                        row_w,
                        row_h,
                        is_selected,
                        skin,
                        s,
                        out,
                    ) {
                        selected_hwnd = Some(entry.hwnd);
                    }
                    if idx + 1 < total_windows {
                        let next_selected = selected_hwnd == Some(snap.windows[idx + 1].hwnd);
                        if !is_selected && !next_selected {
                            let y = ui.cursor().top();
                            paint_ios_inset_divider(
                                ui.painter(),
                                left_rect.left() + 6.0 * s,
                                left_rect.left() + row_w - 4.0 * s,
                                y,
                                skin,
                            );
                        }
                    }
                }
            });
    });
    state.window_pin_selected_hwnd = selected_hwnd;

    // 2b. 右侧详情面板：未选中显示柔光引导占位，选中后提供还原、不透明度与鼠标穿透开关
    let selected_entry = selected_hwnd.and_then(|h| snap.windows.iter().find(|w| w.hwnd == h));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
        if let Some(entry) = selected_entry {
            render_window_pin_detail_pane(ui, right_rect, entry, skin, s, out);
        } else {
            render_window_pin_empty_detail_pane(ui, right_rect, skin, s);
        }
    });
}

/// 左侧窗口列表单行（真实应用图标 + 标题/副标题 + 右侧图钉切换钮；点击主体选中，点击图钉仅切置顶）。
#[allow(clippy::too_many_arguments)]
fn render_window_pin_list_row(
    ui: &mut egui::Ui,
    entry: &ManagedWindowEntry,
    row_w: f32,
    row_h: f32,
    is_selected: bool,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) -> bool {
    let card_bg = ios_group_fill(skin);
    let (row_r, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());

    let pin_sz = (20.0 * s).min(row_h - 6.0 * s).max(16.5 * s);
    let pin_r = Rect::from_center_size(
        Pos2::new(row_r.right() - 4.0 * s - pin_sz * 0.5, row_r.center().y),
        Vec2::splat(pin_sz),
    );
    let select_r = Rect::from_min_max(
        row_r.min,
        Pos2::new((pin_r.left() - 3.5 * s).max(row_r.left() + 40.0 * s), row_r.max.y),
    );

    let row_resp = ui
        .interact(
            select_r,
            ui.id().with(("paw_winpin_row_sel", entry.hwnd)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let pin_resp = ui
        .interact(
            pin_r.expand(1.5 * s),
            ui.id().with(("paw_winpin_row_pin", entry.hwnd)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);

    let raw_title = entry.title.trim();
    let raw_app = entry.app_name.trim();
    let display_title = if !raw_title.is_empty() {
        raw_title
    } else if !raw_app.is_empty() {
        raw_app
    } else {
        "未命名窗口"
    };
    row_resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            is_selected,
            display_title,
        )
    });
    pin_resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            true,
            entry.pinned,
            if entry.pinned { "取消置顶" } else { "置顶" },
        )
    });

    if ui.is_rect_visible(row_r) {
        let painter = ui.painter();
        let bg_r = row_r.shrink2(Vec2::new(0.0, 1.0 * s));
        if is_selected {
            let sel_bg = if skin.is_dark {
                mix_tint(card_bg, PIN_VIOLET, 0.24)
            } else {
                PIN_VIOLET_SOFT_LIGHT
            };
            let sel_rim = if skin.is_dark {
                Color32::from_rgba_unmultiplied(
                    PIN_VIOLET_DARK.r(),
                    PIN_VIOLET_DARK.g(),
                    PIN_VIOLET_DARK.b(),
                    54,
                )
            } else {
                PIN_VIOLET_RIM_LIGHT
            };
            painter.rect_filled(bg_r, 6.5 * s, sel_bg);
            painter.rect_stroke(bg_r, 6.5 * s, Stroke::new(0.75_f32, sel_rim), StrokeKind::Inside);
        } else if row_resp.hovered() {
            painter.rect_filled(bg_r, 6.5 * s, skin.hover_fill);
        }

        // 左侧真实应用图标（无图标时优雅回退为柔彩圆角矢量窗口图标）
        let icon_sz = (17.5 * s).min(row_h - 8.0 * s).max(14.5 * s);
        let icon_r = Rect::from_center_size(
            Pos2::new(row_r.left() + 5.5 * s + icon_sz * 0.5, row_r.center().y),
            Vec2::splat(icon_sz),
        );
        let mut drew_tex = false;
        if let Some(icon_rgba) = entry.icon.as_deref() {
            let key = format!("winpin_{}_{}", entry.pid, entry.hwnd);
            if let Some(tex_id) = resolve_app_icon_texture(ui.ctx(), &key, icon_rgba) {
                painter.image(
                    tex_id,
                    icon_r,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                drew_tex = true;
            }
        }
        if !drew_tex {
            paint_fallback_window_icon(painter, icon_r, entry, skin, s);
        }

        // 中部标题与副标题（双行紧致垂直居中，确保 3 排完整无裁切）
        let text_left = icon_r.right() + 6.0 * s;
        let text_w = (pin_r.left() - 5.0 * s - text_left).max(24.0 * s);
        let title_weight = if is_selected || entry.pinned {
            Weight::Semibold
        } else {
            Weight::Medium
        };
        let title_col = if entry.click_through {
            ensure_contrast_over(IOS_ORANGE, card_bg, 4.2)
        } else {
            skin.text_primary
        };
        let g_title = fit_single_line_galley(
            painter,
            display_title,
            tfont_w(Surface::Panel, TypeRole::Footnote, title_weight, s),
            title_col,
            text_w,
        );
        let sub_txt = format_window_subtitle(entry, display_title);
        let g_sub = fit_single_line_galley(
            painter,
            &sub_txt,
            tfont(Surface::Panel, TypeRole::Caption, s * 0.78),
            skin.text_muted,
            text_w,
        );
        let line_gap = 0.2 * s;
        let stack_h = g_title.size().y + line_gap + g_sub.size().y;
        let y_top = row_r.center().y - stack_h * 0.5;
        paint_crisp_galley(painter, Pos2::new(text_left, y_top), g_title, title_col);
        paint_crisp_galley(
            painter,
            Pos2::new(text_left, y_top + stack_h - g_sub.size().y),
            g_sub,
            skin.text_muted,
        );

        // 右侧图钉切换按钮（已置顶亮紫底白钉；未置顶透明轻描边白/灰钉）
        let pin_rad = 5.5 * s;
        let draw_pin_r = if pin_resp.is_pointer_button_down_on() {
            pin_r.shrink(0.45 * s)
        } else {
            pin_r
        };
        if entry.pinned {
            let (bg_base, fg) = skin.primary_action_colors(PIN_VIOLET);
            let bg = if pin_resp.hovered() {
                mix_tint(bg_base, Color32::WHITE, 0.14)
            } else {
                bg_base
            };
            painter.rect_filled(draw_pin_r, pin_rad, bg);
            paint_window_pin_capsule_glyph(painter, draw_pin_r.center(), 10.6 * s, fg, s);
        } else {
            let bg = if pin_resp.hovered() {
                if skin.is_dark {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 22)
                } else {
                    Color32::from_rgba_unmultiplied(15, 23, 42, 12)
                }
            } else {
                Color32::TRANSPARENT
            };
            let rim = if skin.is_dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, if pin_resp.hovered() { 76 } else { 42 })
            } else {
                Color32::from_rgba_unmultiplied(15, 23, 42, if pin_resp.hovered() { 54 } else { 30 })
            };
            let fg = if pin_resp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            };
            if bg.a() > 0 {
                painter.rect_filled(draw_pin_r, pin_rad, bg);
            }
            painter.rect_stroke(draw_pin_r, pin_rad, Stroke::new(0.85_f32, rim), StrokeKind::Inside);
            paint_window_pin_capsule_glyph(painter, draw_pin_r.center(), 10.2 * s, fg, s);
        }
    }

    if pin_resp.clicked() {
        out.commands.push(StageCommand::WindowPinAction(
            WindowPinCommand::SetPinned {
                hwnd: entry.hwnd,
                pinned: !entry.pinned,
            },
        ));
    }

    row_resp.clicked()
}

/// 右栏未选中窗口时的柔光居中引导态（窗口指针图标 +「从左侧选择窗口」+ 轻副标题）。
fn render_window_pin_empty_detail_pane(
    ui: &mut egui::Ui,
    rect: Rect,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let painter = ui.painter();
    let max_w = (rect.width() - 18.0 * s).max(72.0 * s);
    let g_title = fit_single_line_galley(
        painter,
        "从左侧选择窗口",
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Semibold, s),
        skin.text_primary,
        max_w,
    );
    let g_sub = fit_single_line_galley(
        painter,
        "可设置不透明度和鼠标穿透",
        tfont(Surface::Panel, TypeRole::Caption, s * 0.85),
        skin.text_muted,
        max_w,
    );
    let icon_h = 18.0 * s;
    let gap1 = 5.0 * s;
    let gap2 = 2.5 * s;
    let total_h = icon_h + gap1 + g_title.size().y + gap2 + g_sub.size().y;
    let y0 = rect.center().y - total_h * 0.5;
    let cx = rect.center().x;

    let icon_col = if skin.is_dark {
        mix_tint(skin.text_secondary, PIN_VIOLET_DARK, 0.42)
    } else {
        mix_tint(skin.text_secondary, PIN_VIOLET, 0.35)
    };
    paint_select_window_empty_glyph(painter, Pos2::new(cx, y0 + icon_h * 0.5), 20.0 * s, icon_col);

    let y_title = y0 + icon_h + gap1;
    paint_crisp_galley(
        painter,
        Pos2::new(cx - g_title.size().x * 0.5, y_title),
        g_title,
        skin.text_primary,
    );
    let y_sub = y_title + (total_h - icon_h - gap1 - g_sub.size().y);
    paint_crisp_galley(
        painter,
        Pos2::new(cx - g_sub.size().x * 0.5, y_sub),
        g_sub,
        skin.text_muted,
    );
}

/// 右栏选中窗口详情面板（顶部窗口名 + 还原、中部不透明度滑条、底部鼠标穿透开关）。
fn render_window_pin_detail_pane(
    ui: &mut egui::Ui,
    rect: Rect,
    entry: &ManagedWindowEntry,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) {
    let card_bg = ios_group_fill(skin);
    let violet_ink = if skin.is_dark {
        PIN_VIOLET_DARK
    } else {
        PIN_VIOLET
    };
    let is_modified = entry_is_modified(entry);
    let detail_r = rect.shrink2(Vec2::new(9.5 * s, 5.0 * s));
    let inner_w = detail_r.width().max(80.0 * s);

    ui.allocate_new_ui(
        egui::UiBuilder::new()
            .max_rect(detail_r)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            // Row 1: 窗口名 + 右侧「↺ 还原」
            let hdr_h = 17.5 * s;
            let (hdr_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, hdr_h), Sense::hover());
            let mut restore_clicked = false;
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(hdr_r), |ui| {
                split_row(
                    ui,
                    hdr_h,
                    |ui| {
                        let raw_title = entry.title.trim();
                        let title = if !raw_title.is_empty() {
                            raw_title
                        } else if !entry.app_name.trim().is_empty() {
                            entry.app_name.trim()
                        } else {
                            "未命名窗口"
                        };
                        let max_title_w = (inner_w - 46.0 * s).max(40.0 * s);
                        let g = fit_single_line_galley(
                            ui.painter(),
                            title,
                            tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Semibold, s),
                            skin.text_primary,
                            max_title_w,
                        );
                        let (tr, _) =
                            ui.allocate_exact_size(Vec2::new(g.size().x, hdr_h), Sense::hover());
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(tr.left(), tr.center().y - g.mesh_bounds.center().y),
                            g,
                            skin.text_primary,
                        );
                    },
                    |ui| {
                        if paint_detail_restore_btn(ui, is_modified, skin, s).clicked()
                            && is_modified
                        {
                            restore_clicked = true;
                        }
                    },
                );
            });
            if restore_clicked {
                out.commands.push(StageCommand::WindowPinAction(
                    WindowPinCommand::RestoreWindow { hwnd: entry.hwnd },
                ));
            }

            ui.add_space(3.0 * s);

            // Row 2: 「不透明度」+ 百分比读数 + 全宽淡紫滑条
            let clamped_pct = entry
                .opacity_pct
                .clamp(MIN_WINDOW_OPACITY_PCT, MAX_WINDOW_OPACITY_PCT);
            let lbl_h = 13.5 * s;
            let (lbl_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, lbl_h), Sense::hover());
            let pct_txt = format!("{clamped_pct}%");
            let pct_col = if clamped_pct < MAX_WINDOW_OPACITY_PCT {
                ensure_contrast_over(violet_ink, card_bg, 4.2)
            } else {
                skin.text_primary
            };
            let g_op = ui.painter().layout_no_wrap(
                "不透明度".to_string(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                skin.text_secondary,
            );
            let g_pct = ui.painter().layout_no_wrap(
                pct_txt,
                tfont_w(
                    Surface::Panel,
                    TypeRole::Caption,
                    if clamped_pct < MAX_WINDOW_OPACITY_PCT {
                        Weight::Bold
                    } else {
                        Weight::Medium
                    },
                    s,
                ),
                pct_col,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(lbl_r.left(), lbl_r.center().y - g_op.mesh_bounds.center().y),
                g_op,
                skin.text_secondary,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    lbl_r.right() - g_pct.size().x,
                    lbl_r.center().y - g_pct.mesh_bounds.center().y,
                ),
                g_pct,
                pct_col,
            );

            let span = f32::from(
                MAX_WINDOW_OPACITY_PCT
                    .saturating_sub(MIN_WINDOW_OPACITY_PCT)
                    .max(1),
            );
            let slider_pos = f32::from(clamped_pct.saturating_sub(MIN_WINDOW_OPACITY_PCT)) / span;
            let (dragged_pos, wheel_dir) = paint_opacity_slider(
                ui,
                ui.id().with(("paw_winpin_opacity", entry.hwnd)),
                inner_w,
                18.0 * s,
                4.0 * s,
                slider_pos,
                clamped_pct,
                skin,
                s,
            );
            let next_pct = if let Some(p) = dragged_pos {
                let raw = f32::from(MIN_WINDOW_OPACITY_PCT) + p * span;
                Some(
                    raw.round().clamp(
                        f32::from(MIN_WINDOW_OPACITY_PCT),
                        f32::from(MAX_WINDOW_OPACITY_PCT),
                    ) as u8,
                )
            } else if wheel_dir != 0 {
                let stepped = if wheel_dir > 0 {
                    clamped_pct.saturating_add(5).min(MAX_WINDOW_OPACITY_PCT)
                } else {
                    clamped_pct.saturating_sub(5).max(MIN_WINDOW_OPACITY_PCT)
                };
                Some(stepped)
            } else {
                None
            };
            if let Some(opacity_pct) = next_pct.filter(|&v| v != entry.opacity_pct) {
                out.commands.push(StageCommand::WindowPinAction(
                    WindowPinCommand::SetOpacity {
                        hwnd: entry.hwnd,
                        opacity_pct,
                    },
                ));
            }

            // 细分隔线
            let div_y = (detail_r.bottom() - 22.0 * s).max(ui.cursor().top() + 1.5 * s);
            paint_ios_inset_divider(ui.painter(), detail_r.left(), detail_r.right(), div_y, skin);

            // Row 3: 「鼠标穿透」+ iOS 迷你开关
            let ct_r = Rect::from_min_max(
                Pos2::new(detail_r.left(), div_y + 2.0 * s),
                Pos2::new(detail_r.right(), detail_r.bottom()),
            );
            let mut toggle_ct = false;
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(ct_r), |ui| {
                split_row(
                    ui,
                    ct_r.height().max(18.0 * s),
                    |ui| {
                        let ct_col = if entry.click_through {
                            ensure_contrast_over(IOS_ORANGE, card_bg, 4.2)
                        } else {
                            skin.text_secondary
                        };
                        let g_ct = ui.painter().layout_no_wrap(
                            "鼠标穿透".to_string(),
                            tfont_w(
                                Surface::Panel,
                                TypeRole::Caption,
                                if entry.click_through {
                                    Weight::Semibold
                                } else {
                                    Weight::Medium
                                },
                                s,
                            ),
                            ct_col,
                        );
                        let (r, _) = ui.allocate_exact_size(
                            Vec2::new(g_ct.size().x, ct_r.height().max(18.0 * s)),
                            Sense::hover(),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(r.left(), r.center().y - g_ct.mesh_bounds.center().y),
                            g_ct,
                            ct_col,
                        );
                    },
                    |ui| {
                        if ios_mini_switch(
                            ui,
                            ("paw_winpin_ct_sw", entry.hwnd),
                            entry.click_through,
                            IOS_ORANGE,
                            "鼠标穿透",
                            skin,
                            s,
                        )
                        .clicked()
                        {
                            toggle_ct = true;
                        }
                    },
                );
            });
            if toggle_ct {
                out.commands.push(StageCommand::WindowPinAction(
                    WindowPinCommand::SetClickThrough {
                        hwnd: entry.hwnd,
                        click_through: !entry.click_through,
                    },
                ));
            }
        },
    );
}

/// 顶部紫韵主 CTA 按钮（前置白色斜钉 + 标题 + 内嵌圆角快捷键键帽，贴合双栏参考图）。
fn paint_pin_primary_cta(
    ui: &mut egui::Ui,
    label: &str,
    hotkey: Option<&str>,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let font_lbl = tfont_w(Surface::Panel, TypeRole::Caption, Weight::Semibold, s);
    let font_hk = tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s * 0.86);
    let (_, fg_col) = skin.primary_action_colors(PIN_VIOLET);
    let g_lbl = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_lbl.clone(), fg_col);
    let g_hk = hotkey.map(|hk| ui.painter().layout_no_wrap(hk.to_string(), font_hk.clone(), fg_col));

    let pad_l = 9.0 * s;
    let pad_r = if g_hk.is_some() { 6.5 * s } else { 10.0 * s };
    let icon_w = 10.5 * s;
    let icon_gap = 4.5 * s;
    let hk_gap = 5.5 * s;
    let hk_cap_w = g_hk
        .as_ref()
        .map_or(0.0, |g| (g.size().x + 9.0 * s).max(26.0 * s));
    let w = pad_l
        + icon_w
        + icon_gap
        + g_lbl.size().x
        + if g_hk.is_some() {
            hk_gap + hk_cap_w
        } else {
            0.0
        }
        + pad_r;
    let h = 21.5 * s;

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let draw_r = if resp.is_pointer_button_down_on() {
            rect.shrink(0.4 * s)
        } else {
            rect
        };
        let rad = draw_r.height() * 0.5;
        let (bg_base, fg) = skin.primary_action_colors(PIN_VIOLET);
        let bg = if resp.hovered() {
            mix_tint(bg_base, Color32::WHITE, 0.14)
        } else {
            bg_base
        };
        painter.rect_filled(
            draw_r.translate(Vec2::new(0.0, 1.0 * s)),
            rad,
            Color32::from_rgba_unmultiplied(PIN_VIOLET.r(), PIN_VIOLET.g(), PIN_VIOLET.b(), 64),
        );
        painter.rect_filled(draw_r, rad, bg);
        painter.rect_stroke(
            draw_r,
            rad,
            Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 52)),
            StrokeKind::Inside,
        );

        let icon_c = Pos2::new(draw_r.left() + pad_l + icon_w * 0.5, draw_r.center().y);
        paint_window_pin_capsule_glyph(painter, icon_c, icon_w, fg, s);

        let lbl_x = draw_r.left() + pad_l + icon_w + icon_gap;
        let draw_lbl = painter.layout_no_wrap(label.to_string(), font_lbl, fg);
        paint_crisp_galley(
            painter,
            Pos2::new(lbl_x, draw_r.center().y - draw_lbl.mesh_bounds.center().y),
            draw_lbl,
            fg,
        );

        if let Some(hk) = hotkey {
            let cap_h = 14.5 * s;
            let cap_r = Rect::from_min_size(
                Pos2::new(draw_r.right() - pad_r - hk_cap_w, draw_r.center().y - cap_h * 0.5),
                Vec2::new(hk_cap_w, cap_h),
            );
            painter.rect_filled(
                cap_r,
                cap_h * 0.5,
                Color32::from_rgba_unmultiplied(255, 255, 255, 34),
            );
            painter.rect_stroke(
                cap_r,
                cap_h * 0.5,
                Stroke::new(0.75_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 86)),
                StrokeKind::Inside,
            );
            let draw_hk = painter.layout_no_wrap(hk.to_string(), font_hk, fg);
            paint_crisp_galley(
                painter,
                cap_r.center() - draw_hk.mesh_bounds.center().to_vec2(),
                draw_hk,
                fg,
            );
        }
    }
    resp
}

/// 顶部右侧轻量刷新按钮（无底框双弧刷新图标 +「刷新」）。
fn paint_refresh_ghost_btn(
    ui: &mut egui::Ui,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let font = tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s);
    let g_probe = ui
        .painter()
        .layout_no_wrap("刷新".to_string(), font.clone(), skin.text_secondary);
    let icon_w = 10.5 * s;
    let gap = 4.0 * s;
    let pad_x = 6.0 * s;
    let w = pad_x * 2.0 + icon_w + gap + g_probe.size().x;
    let h = 20.5 * s;

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "刷新"));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if resp.hovered() {
            painter.rect_filled(rect, rect.height() * 0.5, skin.hover_fill);
        }
        let fg = if resp.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let icon_c = Pos2::new(rect.left() + pad_x + icon_w * 0.5, rect.center().y);
        paint_refresh_glyph(painter, icon_c, icon_w, fg);
        let g = painter.layout_no_wrap("刷新".to_string(), font, fg);
        paint_crisp_galley(
            painter,
            Pos2::new(
                rect.left() + pad_x + icon_w + gap,
                rect.center().y - g.mesh_bounds.center().y,
            ),
            g,
            fg,
        );
    }
    resp
}

/// 右栏顶部轻量「↺ 还原」按钮。
fn paint_detail_restore_btn(
    ui: &mut egui::Ui,
    enabled: bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let font = tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s * 0.94);
    let g_probe = ui
        .painter()
        .layout_no_wrap("还原".to_string(), font.clone(), skin.text_secondary);
    let icon_w = 9.5 * s;
    let gap = 3.5 * s;
    let pad_x = 4.5 * s;
    let w = pad_x * 2.0 + icon_w + gap + g_probe.size().x;
    let h = 17.0 * s;

    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, h),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, "还原"));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if enabled && resp.hovered() {
            painter.rect_filled(rect, rect.height() * 0.5, skin.hover_fill);
        }
        let fg = if !enabled {
            Color32::from_rgba_unmultiplied(
                skin.text_muted.r(),
                skin.text_muted.g(),
                skin.text_muted.b(),
                120,
            )
        } else if resp.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let icon_c = Pos2::new(rect.left() + pad_x + icon_w * 0.5, rect.center().y);
        paint_restore_glyph(painter, icon_c, icon_w, fg);
        let g = painter.layout_no_wrap("还原".to_string(), font, fg);
        paint_crisp_galley(
            painter,
            Pos2::new(
                rect.left() + pad_x + icon_w + gap,
                rect.center().y - g.mesh_bounds.center().y,
            ),
            g,
            fg,
        );
    }
    resp
}

/// 窗口未提取到真实 HICON 时的干净矢量圆角回退图标。
fn paint_fallback_window_icon(
    painter: &egui::Painter,
    rect: Rect,
    entry: &ManagedWindowEntry,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let rad = 4.5 * s;
    let bg = if entry.app_name.eq_ignore_ascii_case("explorer") {
        Color32::from_rgb(0xF5, 0xC4, 0x45)
    } else if entry.pinned {
        mix_tint(ios_group_fill(skin), PIN_VIOLET, if skin.is_dark { 0.42 } else { 0.25 })
    } else if skin.is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 24)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 16)
    };
    painter.rect_filled(rect, rad, bg);
    let fg = if entry.app_name.eq_ignore_ascii_case("explorer") {
        Color32::from_rgb(0x8C, 0x5B, 0x0A)
    } else {
        skin.text_secondary
    };
    let inner = rect.shrink(3.5 * s);
    painter.rect_stroke(inner, 2.0 * s, Stroke::new(1.0_f32, fg), StrokeKind::Inside);
    painter.line_segment(
        [
            Pos2::new(inner.left(), inner.top() + 3.0 * s),
            Pos2::new(inner.right(), inner.top() + 3.0 * s),
        ],
        Stroke::new(0.9_f32, fg),
    );
}

/// 右栏空选择态矢量图标：圆角窗口框 + 左上三点 + 右下角斜向指针箭头。
fn paint_select_window_empty_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let u = size / 20.0;
    let sw = (1.35 * u).max(1.1);
    let win_r = Rect::from_center_size(
        Pos2::new(center.x - 1.2 * u, center.y - 0.8 * u),
        Vec2::new(15.2 * u, 11.8 * u),
    );
    painter.rect_stroke(win_r, 2.5 * u, Stroke::new(sw, color), StrokeKind::Inside);
    let bar_y = win_r.top() + 3.6 * u;
    painter.line_segment(
        [Pos2::new(win_r.left() + 0.6 * u, bar_y), Pos2::new(win_r.right() - 0.6 * u, bar_y)],
        Stroke::new((0.95 * u).max(0.85), color.gamma_multiply(0.75)),
    );
    for i in 0..3 {
        painter.circle_filled(
            Pos2::new(win_r.left() + (2.4 + i as f32 * 2.0) * u, win_r.top() + 1.9 * u),
            0.65 * u,
            color,
        );
    }
    // 右下角鼠标斜指针
    let tip = Pos2::new(win_r.right() - 3.6 * u, win_r.bottom() - 4.2 * u);
    let ptr_pts = vec![
        tip,
        Pos2::new(tip.x + 1.3 * u, tip.y + 6.4 * u),
        Pos2::new(tip.x + 3.1 * u, tip.y + 4.4 * u),
        Pos2::new(tip.x + 5.7 * u, tip.y + 4.0 * u),
    ];
    painter.add(egui::Shape::convex_polygon(
        ptr_pts,
        color,
        Stroke::new((0.6 * u).max(0.5), color),
    ));
}

/// 顶部右侧双弧刷新矢量图标。
fn paint_refresh_glyph(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let u = size / 12.0;
    let sw = (1.3 * u).max(1.0);
    let st = Stroke::new(sw, color);
    let r = 4.1 * u;
    for (start_a, sweep) in [(-2.35_f32, 2.25_f32), (0.78_f32, 2.25_f32)] {
        let mut pts = Vec::with_capacity(10);
        for i in 0..=9 {
            let a = start_a + sweep * (i as f32 / 9.0);
            pts.push(Pos2::new(center.x + r * a.cos(), center.y + r * a.sin()));
        }
        painter.add(egui::Shape::line(pts, st));
        let end_a = start_a + sweep;
        let tip = Pos2::new(center.x + r * end_a.cos(), center.y + r * end_a.sin());
        let tx = -end_a.sin();
        let ty = end_a.cos();
        let nx = end_a.cos();
        let ny = end_a.sin();
        painter.line_segment(
            [tip, Pos2::new(tip.x - (tx * 2.1 + nx * 0.8) * u, tip.y - (ty * 2.1 + ny * 0.8) * u)],
            st,
        );
        painter.line_segment(
            [tip, Pos2::new(tip.x - (tx * 0.6 - nx * 2.0) * u, tip.y - (ty * 0.6 - ny * 2.0) * u)],
            st,
        );
    }
}

/// 精简细轨 Soft-iOS 透明度滑条（点击/拖拽 + 悬停滚轮按 5% 步进）。
#[allow(clippy::too_many_arguments)]
fn paint_opacity_slider(
    ui: &mut egui::Ui,
    id: egui::Id,
    width: f32,
    row_h: f32,
    track_h: f32,
    slider_pos: f32,
    _opacity_pct: u8,
    skin: &DesktopSkinPalette,
    s: f32,
) -> (Option<f32>, i32) {
    let hit_h = (track_h + 12.0 * s).clamp(16.0 * s, row_h.max(16.0 * s));
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(width.max(40.0 * s), hit_h), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), track_h));
    let rad = track_h * 0.5;

    let dragged_pos = if (resp.dragged() || resp.clicked()) && track.width() > 1.0 {
        resp.interact_pointer_pos()
            .map(|pt| ((pt.x - track.left()) / track.width()).clamp(0.0, 1.0))
    } else {
        None
    };

    let mut wheel_dir = 0;
    if ui.rect_contains_pointer(rect) {
        super::super::mark_panel_wheel_owned(ui.ctx());
        let wy = ui.input(|i| i.raw_scroll_delta.y);
        if wy.abs() >= 10.0 {
            wheel_dir = if wy > 0.0 { 1 } else { -1 };
            ui.ctx().input_mut(|i| {
                i.raw_scroll_delta = Vec2::ZERO;
                i.smooth_scroll_delta = Vec2::ZERO;
            });
        }
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let draw_pos = dragged_pos.unwrap_or(slider_pos).clamp(0.0, 1.0);
        let track_col = if skin.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 26)
        } else {
            Color32::from_rgba_unmultiplied(15, 23, 42, 22)
        };
        painter.rect_filled(track, rad, track_col);

        let fill_col = if resp.hovered() || resp.dragged() {
            if skin.is_dark {
                Color32::from_rgb(0xC4, 0xB5, 0xFD)
            } else {
                Color32::from_rgb(0x6D, 0x28, 0xD9)
            }
        } else if skin.is_dark {
            PIN_VIOLET_DARK
        } else {
            PIN_VIOLET
        };

        let fill_w = (track.width() * draw_pos).clamp(0.0, track.width());
        if fill_w > 0.6 {
            let fill_rect = Rect::from_min_size(
                track.min,
                Vec2::new(fill_w.max(track_h).min(track.width()), track_h),
            );
            painter.rect_filled(fill_rect, rad, fill_col);
        }

        let knob_r = if resp.hovered() || resp.dragged() {
            5.4 * s
        } else {
            4.9 * s
        };
        let knob_x = (track.left() + fill_w).clamp(track.left() + knob_r, track.right() - knob_r);
        let kc = Pos2::new(knob_x, track.center().y);
        painter.circle_filled(
            Pos2::new(kc.x, kc.y + 0.8 * s),
            knob_r + 0.45 * s,
            Color32::from_black_alpha(if skin.is_dark { 68 } else { 32 }),
        );
        painter.circle_filled(kc, knob_r, Color32::WHITE);
        painter.circle_stroke(
            kc,
            knob_r - 0.55 * s,
            Stroke::new(1.35 * s, fill_col),
        );
    }

    let _ = id;
    (dragged_pos, wheel_dir)
}

/// 柔彩淡底二级动作胶囊（用于「全部恢复」与「热键冲突」暖色提示按钮）。
fn paint_tinted_action_chip(
    ui: &mut egui::Ui,
    label: &str,
    tint: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let font = tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s);
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), skin.text_primary);
    let pad_x = 8.5 * s;
    let h = 19.5 * s;
    let sz = Vec2::new((g.size().x + pad_x * 2.0).max(24.0 * s), h);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.35 * s) } else { rect };
        let mix_ratio = if resp.hovered() {
            if skin.is_dark { 0.34 } else { 0.24 }
        } else if skin.is_dark {
            0.22
        } else {
            0.14
        };
        let raw_bg = mix_tint(ios_group_fill(skin), tint, mix_ratio);
        let bg = Color32::from_rgb(raw_bg.r(), raw_bg.g(), raw_bg.b());
        let fg = ensure_contrast_over(tint, bg, 4.5);
        ui.painter().rect_filled(draw_r, draw_r.height() * 0.5, bg);
        ui.painter().rect_stroke(
            draw_r,
            draw_r.height() * 0.5,
            Stroke::new(
                0.75_f32,
                Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 72),
            ),
            StrokeKind::Inside,
        );
        let draw_g = ui.painter().layout_no_wrap(label.to_string(), font, fg);
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - draw_g.mesh_bounds.center().to_vec2(),
            draw_g,
            fg,
        );
    }
    resp
}

/// 锐利矢量逆时针复位箭头图标（用于单窗口恢复按钮）。
fn paint_restore_glyph(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let u = size / 12.0;
    let sw = (1.35 * u).max(1.0);
    let st = Stroke::new(sw, color);
    let r = 3.9 * u;
    let start_a = -2.45_f32;
    let sweep = TAU * 0.75;
    let mut pts = Vec::with_capacity(14);
    for i in 0..=13 {
        let a = start_a + sweep * (i as f32 / 13.0);
        pts.push(Pos2::new(center.x + r * a.cos(), center.y + r * a.sin()));
    }
    painter.add(egui::Shape::line(pts, st));
    let tip = Pos2::new(center.x + r * start_a.cos(), center.y + r * start_a.sin());
    painter.line_segment([tip, Pos2::new(tip.x + 2.7 * u, tip.y - 0.3 * u)], st);
    painter.line_segment([tip, Pos2::new(tip.x + 0.1 * u, tip.y - 2.7 * u)], st);
}

fn render_window_pin_settings(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    body: &PawPanelBodyData<'_>,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) -> bool {
    let avail_w = ui.available_width().max(220.0 * s);
    let avail_h = ui.available_height().max(88.0 * s);
    let (card_r, _) = ui.allocate_exact_size(Vec2::new(avail_w, avail_h), Sense::hover());
    own_panel_wheel_in_rect(ui, card_r);
    paint_ios_group_card(ui.painter(), card_r, 12.0 * s, skin, s);

    let mut tb_cfg = body.settings.toolbox.clone();
    let mut dirty = false;

    // 捕获内联快捷键录制键盘输入（复用截图模块的组合键采集逻辑）
    if state.recording_window_pin_hotkey {
        match ui.input(capture_hotkey_from_egui) {
            Some(Ok(new_hk)) => {
                tb_cfg.window_pin.hotkey = new_hk;
                tb_cfg.window_pin.hotkey_enabled = true;
                state.recording_window_pin_hotkey = false;
                state.window_pin_hotkey_conflict = None;
                dirty = true;
            }
            Some(Err(())) => {
                state.recording_window_pin_hotkey = false;
            }
            None => {}
        }
    }

    let row_h = 28.0 * s;
    let card_bg = ios_group_fill(skin);

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(card_r.shrink(4.0 * s)), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("paw_tb_window_pin_settings_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .max_height((card_r.height() - 8.0 * s).max(40.0 * s))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let row_w = (card_r.width() - 20.0 * s).max(160.0 * s);

                // Row 1: 全局置顶快捷键开关
                let (r1, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(r1.translate(Vec2::new(6.0 * s, 0.0))),
                    |ui| {
                        split_row(
                            ui,
                            row_h,
                            |ui| {
                                paint_settings_row_title(ui, "全局置顶快捷键", row_h, skin, s);
                            },
                            |ui| {
                                if ios_mini_switch(
                                    ui,
                                    "paw_winpin_hk_sw",
                                    tb_cfg.window_pin.hotkey_enabled,
                                    IOS_GREEN,
                                    "全局置顶快捷键",
                                    skin,
                                    s,
                                )
                                .clicked()
                                {
                                    tb_cfg.window_pin.hotkey_enabled =
                                        !tb_cfg.window_pin.hotkey_enabled;
                                    dirty = true;
                                }
                            },
                        );
                    },
                );
                paint_ios_inset_divider(
                    ui.painter(),
                    r1.left() + 6.0 * s,
                    r1.right() + 6.0 * s,
                    r1.bottom(),
                    skin,
                );

                // Row 2: 快捷键录制按钮 + 恢复默认 + 冲突内联提示
                let (r2, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(r2.translate(Vec2::new(6.0 * s, 0.0))),
                    |ui| {
                        split_row(
                            ui,
                            row_h,
                            |ui| {
                                paint_settings_row_title(ui, "置顶热键", row_h, skin, s);
                            },
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 5.0 * s;
                                let rec_label = if state.recording_window_pin_hotkey {
                                    "请按下组合键… (Esc 取消)".to_string()
                                } else if tb_cfg.window_pin.hotkey.trim().is_empty() {
                                    DEFAULT_WINDOW_PIN_HOTKEY.to_string()
                                } else {
                                    tb_cfg.window_pin.hotkey.clone()
                                };
                                if toolbox_pill_btn(
                                    ui,
                                    &rec_label,
                                    state.recording_window_pin_hotkey,
                                    None,
                                    PIN_VIOLET,
                                    skin,
                                    s,
                                )
                                .clicked()
                                {
                                    state.recording_window_pin_hotkey =
                                        !state.recording_window_pin_hotkey;
                                }
                                if tb_cfg.window_pin.hotkey != DEFAULT_WINDOW_PIN_HOTKEY
                                    && !state.recording_window_pin_hotkey
                                    && toolbox_action_chip(ui, "默认", false, PIN_VIOLET, skin, s)
                                        .clicked()
                                {
                                    tb_cfg.window_pin.hotkey =
                                        DEFAULT_WINDOW_PIN_HOTKEY.to_string();
                                    state.window_pin_hotkey_conflict = None;
                                    dirty = true;
                                }
                            },
                        );
                    },
                );
                if let Some(conflict) = state
                    .window_pin_hotkey_conflict
                    .as_deref()
                    .filter(|c| !c.is_empty())
                {
                    let warn_h = 18.0 * s;
                    let (rc, _) =
                        ui.allocate_exact_size(Vec2::new(row_w, warn_h), Sense::hover());
                    let warn_col = ensure_contrast_over(IOS_ORANGE, card_bg, 4.2);
                    let g = fit_single_line_galley(
                        ui.painter(),
                        conflict,
                        tfont(Surface::Panel, TypeRole::Caption, s),
                        warn_col,
                        (row_w - 12.0 * s).max(80.0 * s),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(rc.left() + 6.0 * s, rc.center().y - g.mesh_bounds.center().y),
                        g,
                        warn_col,
                    );
                }
                paint_ios_inset_divider(
                    ui.painter(),
                    r2.left() + 6.0 * s,
                    r2.right() + 6.0 * s,
                    ui.cursor().top(),
                    skin,
                );

                // Row 3: 顶部灵动岛显示状态药丸开关
                let (r3, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(r3.translate(Vec2::new(6.0 * s, 0.0))),
                    |ui| {
                        split_row(
                            ui,
                            row_h,
                            |ui| {
                                paint_settings_row_title(
                                    ui,
                                    "顶部灵动岛显示状态药丸",
                                    row_h,
                                    skin,
                                    s,
                                );
                            },
                            |ui| {
                                if ios_mini_switch(
                                    ui,
                                    "paw_winpin_capsule_sw",
                                    tb_cfg.window_pin.show_in_capsule,
                                    IOS_GREEN,
                                    "顶部灵动岛显示状态药丸",
                                    skin,
                                    s,
                                )
                                .clicked()
                                {
                                    tb_cfg.window_pin.show_in_capsule =
                                        !tb_cfg.window_pin.show_in_capsule;
                                    state.window_pin_show_in_capsule =
                                        tb_cfg.window_pin.show_in_capsule;
                                    dirty = true;
                                }
                            },
                        );
                    },
                );
                paint_ios_inset_divider(
                    ui.painter(),
                    r3.left() + 6.0 * s,
                    r3.right() + 6.0 * s,
                    r3.bottom(),
                    skin,
                );

                // Row 4: 退出 Pawkit 自动恢复全部窗口开关
                let (r4, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(r4.translate(Vec2::new(6.0 * s, 0.0))),
                    |ui| {
                        split_row(
                            ui,
                            row_h,
                            |ui| {
                                paint_settings_row_title(
                                    ui,
                                    "退出小兜自动恢复全部窗口",
                                    row_h,
                                    skin,
                                    s,
                                );
                            },
                            |ui| {
                                if ios_mini_switch(
                                    ui,
                                    "paw_winpin_restore_exit_sw",
                                    tb_cfg.window_pin.restore_on_exit,
                                    IOS_GREEN,
                                    "退出小兜自动恢复全部窗口",
                                    skin,
                                    s,
                                )
                                .clicked()
                                {
                                    tb_cfg.window_pin.restore_on_exit =
                                        !tb_cfg.window_pin.restore_on_exit;
                                    dirty = true;
                                }
                            },
                        );
                    },
                );
            });
    });

    if dirty {
        out.commands
            .push(StageCommand::UpdateToolboxConfig(Box::new(tb_cfg)));
    }
    state.recording_window_pin_hotkey
}

fn paint_settings_row_title(
    ui: &mut egui::Ui,
    title: &str,
    row_h: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let g = fit_single_line_galley(
        ui.painter(),
        title,
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        skin.text_primary,
        (ui.available_width() - 6.0 * s).max(60.0 * s),
    );
    let (r, _) = ui.allocate_exact_size(Vec2::new(g.size().x, row_h), Sense::hover());
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
        g,
        skin.text_primary,
    );
}
