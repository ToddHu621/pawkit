//! 子工具 ②：精准秒表（分字号基线对齐毫秒读数 + 右侧双堆叠圆角胶囊键 + 分组计次表 + 胶囊状态药丸）。

use super::super::assistant_tabs::mix_tint;
use super::super::tab_helpers::galley_baseline_y;
use super::super::*;
use super::capsule::{CapsuleToolboxPill, CapsuleToolboxTone};
use super::icons::paint_stopwatch_app_icon;
use super::ios_ui::{
    ios_group_fill, ios_well_fill, paint_ios_group_card, paint_ios_inset_divider,
    toolbox_action_chip, toolbox_pill_btn, IOS_BLUE, IOS_GREEN, IOS_ORANGE, IOS_RED,
};
use super::registry::{LauncherBadge, ToolboxToolModule};
use super::{ToolboxSubview, ToolboxUiState};
use crate::assist::toolbox_data::{format_stopwatch_duration, ToolboxTool};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};
use chrono::{DateTime, Local};
use std::f32::consts::TAU;
use std::time::Duration;

pub(super) struct StopwatchTool;

impl ToolboxToolModule for StopwatchTool {
    fn tool(&self) -> ToolboxTool {
        ToolboxTool::Stopwatch
    }

    fn header_title(&self, _state: &ToolboxUiState) -> &'static str {
        "秒表"
    }

    fn launcher_badge(&self, state: &ToolboxUiState, _settings: &Settings) -> LauncherBadge {
        if state.stopwatch.running {
            LauncherBadge::Dot(IOS_GREEN)
        } else {
            LauncherBadge::None
        }
    }

    fn launcher_caption(&self, state: &ToolboxUiState) -> Option<String> {
        if state.stopwatch.running {
            let total_s = state.stopwatch.elapsed().as_secs();
            Some(format!("{:02}:{:02}", total_s / 60, total_s % 60))
        } else {
            None
        }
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
        paint_stopwatch_app_icon(painter, rect, skin, hovered, dimmed, s);
    }

    fn render_body(
        &self,
        state: &mut ToolboxUiState,
        ui: &mut egui::Ui,
        _body: &PawPanelBodyData<'_>,
        accent: Color32,
        skin: &DesktopSkinPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) -> bool {
        render_toolbox_stopwatch(state, ui, accent, skin, s, out);
        false
    }

    fn next_repaint_wait(
        &self,
        state: &mut ToolboxUiState,
        _body: &PawPanelBodyData<'_>,
    ) -> Option<Duration> {
        if state.stopwatch.running {
            Some(match state.subview {
                ToolboxSubview::Tool(ToolboxTool::Stopwatch) => Duration::from_millis(33),
                ToolboxSubview::Launcher => Duration::from_millis(250),
                _ => Duration::from_secs(1),
            })
        } else {
            None
        }
    }

    fn capsule_priority(&self) -> u8 {
        20
    }

    fn capsule_pill(
        &self,
        state: &ToolboxUiState,
        _now: DateTime<Local>,
    ) -> Option<CapsuleToolboxPill> {
        if !state.store.stopwatch_show_in_capsule {
            return None;
        }
        let elapsed = state.stopwatch.elapsed();
        let total_secs = elapsed.as_secs();
        let secs = total_secs % 60;
        let mins = (total_secs / 60) % 60;
        let hours = total_secs / 3600;
        let text = if hours > 0 {
            format!("{hours}:{mins:02}:{secs:02}")
        } else {
            format!("{mins:02}:{secs:02}")
        };
        let tone = if state.stopwatch.running {
            CapsuleToolboxTone::Emerald
        } else if !elapsed.is_zero() {
            CapsuleToolboxTone::Amber
        } else {
            CapsuleToolboxTone::MutedNeutral
        };
        Some(CapsuleToolboxPill {
            tool: ToolboxTool::Stopwatch,
            text,
            tone,
        })
    }

    fn paint_capsule_glyph(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        color: Color32,
        _s: f32,
    ) {
        super::super::paint_stopwatch_glyph(painter, center, size * 0.92, color);
    }

    fn collapsed_capsule_tick_wait(
        &self,
        state: &ToolboxUiState,
        now: DateTime<Local>,
    ) -> Option<Duration> {
        if state.store.stopwatch_show_in_capsule && state.stopwatch.running {
            Some(crate::shell::system_clock::next_clock_tick_wait(now, true))
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StopwatchBtnIcon {
    Play,
    Pause,
    Flag,
    Reset,
}

fn paint_stopwatch_btn_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    icon: StopwatchBtnIcon,
    color: Color32,
) {
    let u = size / 12.0;
    match icon {
        StopwatchBtnIcon::Play => {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(center.x - 3.0 * u, center.y - 4.2 * u),
                    Pos2::new(center.x + 4.2 * u, center.y),
                    Pos2::new(center.x - 3.0 * u, center.y + 4.2 * u),
                ],
                color,
                Stroke::NONE,
            ));
        }
        StopwatchBtnIcon::Pause => {
            let bw = (2.3 * u).max(1.8);
            let bh = 7.8 * u;
            let br = (0.8 * u).max(0.6);
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(center.x - 2.2 * u, center.y), Vec2::new(bw, bh)),
                br,
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(center.x + 2.2 * u, center.y), Vec2::new(bw, bh)),
                br,
                color,
            );
        }
        StopwatchBtnIcon::Flag => {
            let sw = (1.3 * u).max(1.0);
            let st = Stroke::new(sw, color);
            let pole_x = center.x - 3.0 * u;
            painter.line_segment(
                [
                    Pos2::new(pole_x, center.y - 4.5 * u),
                    Pos2::new(pole_x, center.y + 4.6 * u),
                ],
                st,
            );
            let flag_pts = vec![
                Pos2::new(pole_x, center.y - 4.2 * u),
                Pos2::new(center.x + 3.6 * u, center.y - 2.2 * u),
                Pos2::new(pole_x, center.y + 0.4 * u),
            ];
            painter.add(egui::Shape::convex_polygon(flag_pts, color, Stroke::NONE));
        }
        StopwatchBtnIcon::Reset => {
            let sw = (1.35 * u).max(1.0);
            let st = Stroke::new(sw, color);
            let r = 3.8 * u;
            let mut pts = Vec::with_capacity(14);
            for i in 0..=13 {
                let a = -0.55 + (TAU * 0.76) * (i as f32 / 13.0);
                pts.push(Pos2::new(center.x + r * a.cos(), center.y + r * a.sin()));
            }
            painter.add(egui::Shape::line(pts, st));
            let tip = Pos2::new(
                center.x + r * (-0.55_f32).cos(),
                center.y + r * (-0.55_f32).sin(),
            );
            painter.line_segment([tip, Pos2::new(tip.x - 2.6 * u, tip.y - 0.5 * u)], st);
            painter.line_segment([tip, Pos2::new(tip.x - 0.3 * u, tip.y - 2.8 * u)], st);
        }
    }
}

/// 秒表右侧堆叠全宽圆角按钮（支持主实心蓝/红与次级卡片/禁用态 + 矢量图标 + 居中字标）。
#[allow(clippy::too_many_arguments)]
fn stopwatch_pill_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: egui::Id,
    icon: StopwatchBtnIcon,
    label: &str,
    solid_fill: Option<Color32>,
    enabled: bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut resp = ui.interact(rect, id, sense);
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));

    if ui.is_rect_visible(rect) {
        let r = 9.0 * s;
        let pressed = enabled && resp.is_pointer_button_down_on();
        let hovered = enabled && resp.hovered();
        let draw_r = if pressed { rect.shrink(0.5 * s) } else { rect };

        let (bg, border, fg) = if let Some(fill) = solid_fill {
            let bg = if hovered {
                mix_tint(fill, Color32::WHITE, 0.10)
            } else {
                fill
            };
            (bg, None, Color32::WHITE)
        } else if !enabled {
            let bg = if skin.is_dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 14)
            } else {
                Color32::from_rgb(0xEB, 0xEE, 0xF3)
            };
            let rim = if skin.is_dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 16)
            } else {
                Color32::from_rgb(0xDE, 0xE3, 0xEC)
            };
            let fg = if skin.is_dark {
                skin.text_muted.gamma_multiply(0.60)
            } else {
                Color32::from_rgb(0x98, 0xA2, 0xB3)
            };
            (bg, Some(rim), fg)
        } else {
            let base = if skin.is_dark {
                ios_group_fill(skin)
            } else {
                Color32::WHITE
            };
            let bg = if hovered {
                mix_tint(base, skin.hover_fill, 0.75)
            } else {
                base
            };
            let rim = if skin.is_dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 28)
            } else {
                Color32::from_rgb(0xD5, 0xDC, 0xE6)
            };
            (bg, Some(rim), skin.text_primary)
        };

        if solid_fill.is_some() {
            ui.painter().rect_filled(
                draw_r.translate(Vec2::new(0.0, 1.0 * s)),
                r,
                Color32::from_rgba_unmultiplied(
                    bg.r(),
                    bg.g(),
                    bg.b(),
                    if skin.is_dark { 58 } else { 42 },
                ),
            );
        }
        ui.painter().rect_filled(draw_r, r, bg);
        if let Some(rim) = border {
            ui.painter()
                .rect_stroke(draw_r, r, Stroke::new(0.85_f32, rim), StrokeKind::Inside);
        }

        let g = ui.painter().layout_no_wrap(
            label.to_string(),
            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
            fg,
        );
        let icon_sz = 10.5 * s;
        let gap = 5.0 * s;
        let total_w = icon_sz + gap + g.size().x;
        let start_x = draw_r.center().x - total_w * 0.5;
        paint_stopwatch_btn_icon(
            ui.painter(),
            Pos2::new(start_x + icon_sz * 0.5, draw_r.center().y),
            icon_sz,
            icon,
            fg,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                start_x + icon_sz + gap,
                draw_r.center().y - g.mesh_bounds.center().y,
            ),
            g,
            fg,
        );
    }
    resp
}

/// 将秒表时长拆分为主读数与百分秒尾巴，如 `("00:00", ".00")` 或 `("1:02:03", ".45")`。
fn split_stopwatch_duration(dur: Duration) -> (String, String) {
    let total_cs = (dur.as_millis() / 10) as u64;
    let cs = total_cs % 100;
    let total_secs = total_cs / 100;
    let secs = total_secs % 60;
    let mins = (total_secs / 60) % 60;
    let hours = total_secs / 3600;
    let main = if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    };
    (main, format!(".{cs:02}"))
}

fn render_toolbox_stopwatch(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
    _out: &mut PawFrameOutput,
) {
    let elapsed = state.stopwatch.elapsed();
    let running = state.stopwatch.running;
    let has_elapsed = elapsed > Duration::ZERO || !state.stopwatch.laps.is_empty();
    let no_laps = state.stopwatch.laps.is_empty();
    let total_w = ui.available_width();
    let avail_h = ui.available_height().max(84.0 * s);

    let mut click_primary = !ui.ctx().wants_keyboard_input()
        && ui.ctx().memory(|m| m.focused().is_none())
        && ui.input(|i| {
            i.events.iter().any(|ev| {
                matches!(
                    ev,
                    egui::Event::Key {
                        key: egui::Key::Space,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        });
    let mut click_lap = false;
    let mut click_reset = false;
    let mut copy_laps = false;

    let (main_part, centis_part) = split_stopwatch_duration(elapsed);
    let (primary_lbl, primary_icon, primary_fill) = if running {
        ("暂停", StopwatchBtnIcon::Pause, IOS_RED)
    } else if has_elapsed {
        ("继续", StopwatchBtnIcon::Play, IOS_BLUE)
    } else {
        ("开始", StopwatchBtnIcon::Play, IOS_BLUE)
    };

    if no_laps {
        let stage_h = (avail_h - 4.0 * s).clamp(88.0 * s, 100.0 * s);
        ui.add_space(((avail_h - stage_h) * 0.5).max(0.0));
        let (stage_r, _) =
            ui.allocate_exact_size(Vec2::new(total_w, stage_h), Sense::hover());
        let card_r = 12.0 * s;
        let card_bg = if skin.is_dark {
            mix_tint(
                ios_group_fill(skin),
                Color32::from_rgb(0x3B, 0x82, 0xF6),
                0.08,
            )
        } else {
            Color32::from_rgb(0xF6, 0xF8, 0xFC)
        };
        let card_rim = if skin.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 20)
        } else {
            Color32::from_rgb(0xE2, 0xE8, 0xF0)
        };
        ui.painter().rect_filled(
            stage_r.translate(Vec2::new(0.0, 1.0 * s)),
            card_r,
            Color32::from_black_alpha(if skin.is_dark { 28 } else { 10 }),
        );
        ui.painter().rect_filled(stage_r, card_r, card_bg);
        ui.painter().rect_stroke(
            stage_r,
            card_r,
            Stroke::new(0.85_f32, card_rim),
            StrokeKind::Inside,
        );

        let inner = stage_r.shrink2(Vec2::new(14.0 * s, 7.0 * s));
        let left_w = (inner.width() * 0.61).max(130.0 * s);
        let right_w = (inner.width() * 0.35).max(96.0 * s);
        let left_r = Rect::from_min_size(inner.min, Vec2::new(left_w, inner.height()));
        let right_r = Rect::from_min_size(
            Pos2::new(inner.right() - right_w, inner.top()),
            Vec2::new(right_w, inner.height()),
        );

        let (dot_col, status_txt, status_col) = if running {
            (
                IOS_GREEN,
                "计时中",
                ensure_contrast_over(IOS_GREEN, card_bg, 4.0),
            )
        } else if has_elapsed {
            (
                IOS_ORANGE,
                "已暂停",
                ensure_contrast_over(IOS_ORANGE, card_bg, 4.0),
            )
        } else {
            (skin.text_muted, "就绪", skin.text_secondary)
        };
        let g_status = ui.painter().layout_no_wrap(
            status_txt.to_string(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
            status_col,
        );

        let navy_ink = if skin.is_dark {
            Color32::from_rgb(0xF8, 0xFA, 0xFC)
        } else {
            Color32::from_rgb(0x0F, 0x27, 0x44)
        };
        let cs_ink = if skin.is_dark {
            Color32::from_rgb(0x94, 0xA3, 0xB8)
        } else {
            Color32::from_rgb(0x6B, 0x7D, 0x96)
        };

        let mut main_scale = s * 1.15;
        let mut cs_scale = s;
        let mut g_main = ui.painter().layout_no_wrap(
            main_part.clone(),
            tfont_w(Surface::Panel, TypeRole::Display, Weight::Bold, main_scale),
            navy_ink,
        );
        let mut g_cs = ui.painter().layout_no_wrap(
            centis_part.clone(),
            tfont_w(Surface::Panel, TypeRole::Numeral, Weight::Bold, cs_scale),
            cs_ink,
        );
        if g_main.size().x + g_cs.size().x + 2.0 * s > left_r.width() {
            main_scale = s * 0.92;
            cs_scale = s * 0.85;
            g_main = ui.painter().layout_no_wrap(
                main_part.clone(),
                tfont_w(Surface::Panel, TypeRole::Display, Weight::Bold, main_scale),
                navy_ink,
            );
            g_cs = ui.painter().layout_no_wrap(
                centis_part.clone(),
                tfont_w(Surface::Panel, TypeRole::Numeral, Weight::Bold, cs_scale),
                cs_ink,
            );
        }

        let row1_h = 13.5 * s;
        let row2_h = g_main.mesh_bounds.height().max(26.0 * s);
        let row3_h = 16.5 * s;
        let gap1 = 3.5 * s;
        let gap2 = 5.5 * s;
        let stack_h = row1_h + gap1 + row2_h + gap2 + row3_h;
        let y0 = left_r.center().y - stack_h * 0.5;

        let r1_cy = y0 + row1_h * 0.5;
        ui.painter()
            .circle_filled(Pos2::new(left_r.left() + 3.0 * s, r1_cy), 2.6 * s, dot_col);
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                left_r.left() + 9.5 * s,
                r1_cy - g_status.mesh_bounds.center().y,
            ),
            g_status,
            status_col,
        );

        let main_top_y = y0 + row1_h + gap1 - g_main.mesh_bounds.min.y;
        let base_delta = galley_baseline_y(&g_main) - galley_baseline_y(&g_cs);
        let main_w = g_main.size().x;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(left_r.left(), main_top_y),
            g_main,
            navy_ink,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(left_r.left() + main_w + 1.0 * s, main_top_y + base_delta),
            g_cs,
            cs_ink,
        );

        let r3_cy = y0 + row1_h + gap1 + row2_h + gap2 + row3_h * 0.5;
        let key_w = 34.0 * s;
        let key_h = 16.0 * s;
        let key_r = Rect::from_min_size(
            Pos2::new(left_r.left(), r3_cy - key_h * 0.5),
            Vec2::new(key_w, key_h),
        );
        let key_bg = if skin.is_dark {
            ios_well_fill(skin)
        } else {
            Color32::WHITE
        };
        let key_rim = if skin.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 28)
        } else {
            Color32::from_rgb(0xCB, 0xD5, 0xE1)
        };
        ui.painter().rect_filled(
            key_r.translate(Vec2::new(0.0, 0.9 * s)),
            4.5 * s,
            Color32::from_black_alpha(if skin.is_dark { 36 } else { 14 }),
        );
        ui.painter().rect_filled(key_r, 4.5 * s, key_bg);
        ui.painter().rect_stroke(
            key_r,
            4.5 * s,
            Stroke::new(0.85_f32, key_rim),
            StrokeKind::Inside,
        );
        let g_space = ui.painter().layout_no_wrap(
            "空格".to_string(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s * 0.94),
            skin.text_secondary,
        );
        paint_crisp_galley(
            ui.painter(),
            key_r.center() - g_space.mesh_bounds.center().to_vec2(),
            g_space,
            skin.text_secondary,
        );
        let g_hint = ui.painter().layout_no_wrap(
            "启停".to_string(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            skin.text_muted,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                key_r.right() + 5.0 * s,
                r3_cy - g_hint.mesh_bounds.center().y,
            ),
            g_hint,
            skin.text_muted,
        );

        let btn_h = 31.0 * s;
        let btn_gap = 7.0 * s;
        let btns_h = btn_h * 2.0 + btn_gap;
        let btn_y0 = right_r.center().y - btns_h * 0.5;
        let top_btn_r = Rect::from_min_size(
            Pos2::new(right_r.left(), btn_y0),
            Vec2::new(right_r.width(), btn_h),
        );
        let bot_btn_r = Rect::from_min_size(
            Pos2::new(right_r.left(), btn_y0 + btn_h + btn_gap),
            Vec2::new(right_r.width(), btn_h),
        );

        if stopwatch_pill_button(
            ui,
            top_btn_r,
            ui.id().with("sw_primary_pill"),
            primary_icon,
            primary_lbl,
            Some(primary_fill),
            true,
            skin,
            s,
        )
        .clicked()
        {
            click_primary = true;
        }

        let (sec_lbl, sec_icon, sec_enabled) = if running {
            ("计次", StopwatchBtnIcon::Flag, true)
        } else if has_elapsed {
            ("重置", StopwatchBtnIcon::Reset, true)
        } else {
            ("计次", StopwatchBtnIcon::Flag, false)
        };
        if stopwatch_pill_button(
            ui,
            bot_btn_r,
            ui.id().with("sw_secondary_pill"),
            sec_icon,
            sec_lbl,
            None,
            sec_enabled,
            skin,
            s,
        )
        .clicked()
            && sec_enabled
        {
            if running {
                click_lap = true;
            } else {
                click_reset = true;
            }
        }
    } else {
        let copy_lbl = state.active_copy_feedback().unwrap_or("复制");
        let top_h = 30.0 * s;
        let (top_r, _) = ui.allocate_exact_size(Vec2::new(total_w, top_h), Sense::hover());
        paint_ios_group_card(ui.painter(), top_r, 10.5 * s, skin, s);
        let top_in = top_r.shrink2(Vec2::new(10.0 * s, 2.0 * s));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(top_in), |ui| {
            split_row(
                ui,
                top_in.height(),
                |ui| {
                    let navy_ink = if skin.is_dark {
                        Color32::from_rgb(0xF8, 0xFA, 0xFC)
                    } else {
                        Color32::from_rgb(0x0F, 0x27, 0x44)
                    };
                    let cs_ink = if skin.is_dark {
                        Color32::from_rgb(0x94, 0xA3, 0xB8)
                    } else {
                        Color32::from_rgb(0x6B, 0x7D, 0x96)
                    };
                    let gm = ui.painter().layout_no_wrap(
                        main_part.clone(),
                        tfont_w(Surface::Panel, TypeRole::Numeral, Weight::Bold, s),
                        navy_ink,
                    );
                    let gc = ui.painter().layout_no_wrap(
                        centis_part.clone(),
                        tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
                        cs_ink,
                    );
                    let mw = gm.size().x;
                    let total_txt_w = mw + gc.size().x + 1.0 * s;
                    let (r, _) = ui.allocate_exact_size(
                        Vec2::new(total_txt_w, top_in.height()),
                        Sense::hover(),
                    );
                    let my = r.center().y - gm.mesh_bounds.center().y;
                    let delta = galley_baseline_y(&gm) - galley_baseline_y(&gc);
                    paint_crisp_galley(ui.painter(), Pos2::new(r.left(), my), gm, navy_ink);
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(r.left() + mw + 1.0 * s, my + delta),
                        gc,
                        cs_ink,
                    );
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0 * s;
                    if toolbox_pill_btn(ui, primary_lbl, true, None, primary_fill, skin, s)
                        .clicked()
                    {
                        click_primary = true;
                    }
                    if running {
                        if toolbox_action_chip(ui, "计次", false, IOS_BLUE, skin, s).clicked() {
                            click_lap = true;
                        }
                    } else if has_elapsed
                        && toolbox_action_chip(ui, "重置", false, IOS_BLUE, skin, s).clicked()
                    {
                        click_reset = true;
                    }
                    if toolbox_action_chip(ui, copy_lbl, false, accent, skin, s).clicked() {
                        copy_laps = true;
                    }
                },
            );
        });
    }

    if copy_laps {
        let report = state.stopwatch.format_laps_report();
        ui.ctx().copy_text(report);
        state.trigger_copy_feedback("已复制 ✓");
    }
    if click_primary {
        state.stopwatch.start_or_pause();
    } else if click_lap {
        state.stopwatch.record_lap();
    } else if click_reset {
        state.stopwatch.reset();
    }

    if no_laps {
        return;
    }

    ui.add_space(5.0 * s);
    let list_h = ui.available_height().max(48.0 * s);
    let (list_r, _) = ui.allocate_exact_size(Vec2::new(total_w, list_h), Sense::hover());
    paint_ios_group_card(ui.painter(), list_r, 10.5 * s, skin, s);
    let list_in = list_r.shrink2(Vec2::new(10.0 * s, 3.0 * s));

    let (fastest, slowest) = state.stopwatch.fastest_slowest_lap_indices();
    let total_laps = state.stopwatch.laps.len();
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(list_in), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("paw_toolbox_stopwatch_laps")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .max_height(list_in.height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (vis_idx, (orig_idx, lap)) in
                    state.stopwatch.laps.iter().enumerate().rev().enumerate()
                {
                    let is_fast = fastest == Some(orig_idx);
                    let is_slow = slowest == Some(orig_idx);
                    let tag_col = if is_fast {
                        ensure_contrast_over(IOS_GREEN, ios_group_fill(skin), 3.8)
                    } else if is_slow {
                        ensure_contrast_over(IOS_RED, ios_group_fill(skin), 3.8)
                    } else {
                        skin.text_secondary
                    };
                    split_row(
                        ui,
                        21.0 * s,
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0 * s;
                            let idx_txt = format!("计次 {:02}", lap.index);
                            let g1 = ui.painter().layout_no_wrap(
                                idx_txt,
                                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
                                tag_col,
                            );
                            let (r1, _) = ui.allocate_exact_size(
                                Vec2::new(g1.size().x, 21.0 * s),
                                Sense::hover(),
                            );
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(r1.left(), r1.center().y - g1.mesh_bounds.center().y),
                                g1,
                                tag_col,
                            );
                            if is_fast || is_slow {
                                let badge = if is_fast { "最快" } else { "最慢" };
                                let gb = ui.painter().layout_no_wrap(
                                    badge.to_string(),
                                    tfont_w(
                                        Surface::Panel,
                                        TypeRole::Caption,
                                        Weight::Bold,
                                        s * 0.88,
                                    ),
                                    tag_col,
                                );
                                let pr_sz = Vec2::new(gb.size().x + 9.0 * s, 14.0 * s);
                                let (rb, _) = ui.allocate_exact_size(pr_sz, Sense::hover());
                                let bg = Color32::from_rgba_unmultiplied(
                                    tag_col.r(),
                                    tag_col.g(),
                                    tag_col.b(),
                                    if skin.is_dark { 36 } else { 24 },
                                );
                                ui.painter().rect_filled(rb, rb.height() * 0.5, bg);
                                paint_crisp_galley(
                                    ui.painter(),
                                    rb.center() - gb.mesh_bounds.center().to_vec2(),
                                    gb,
                                    tag_col,
                                );
                            }
                        },
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 12.0 * s;
                            let total_g = ui.painter().layout_no_wrap(
                                format_stopwatch_duration(lap.total),
                                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
                                skin.text_primary,
                            );
                            let (rt, _) = ui.allocate_exact_size(
                                Vec2::new(total_g.size().x, 21.0 * s),
                                Sense::hover(),
                            );
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(
                                    rt.left(),
                                    rt.center().y - total_g.mesh_bounds.center().y,
                                ),
                                total_g,
                                skin.text_primary,
                            );
                            let split_g = ui.painter().layout_no_wrap(
                                format!("+{}", format_stopwatch_duration(lap.split)),
                                tfont(Surface::Panel, TypeRole::Caption, s),
                                tag_col,
                            );
                            let (rs, _) = ui.allocate_exact_size(
                                Vec2::new(split_g.size().x, 21.0 * s),
                                Sense::hover(),
                            );
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(
                                    rs.left(),
                                    rs.center().y - split_g.mesh_bounds.center().y,
                                ),
                                split_g,
                                tag_col,
                            );
                        },
                    );
                    if vis_idx + 1 < total_laps {
                        paint_ios_inset_divider(
                            ui.painter(),
                            list_in.left(),
                            list_in.right(),
                            ui.cursor().top(),
                            skin,
                        );
                    }
                }
            });
    });
}
