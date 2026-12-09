//! 无线设备分页：蓝牙外设实时电量环（BLE GATT / Windows PnP）与 2.4G 接收器状态卡片。

use super::tab_helpers::fit_single_line_galley;
use super::*;
use crate::assist::bluetooth::{BatterySource, BtDevice, BtDeviceKind, TwsBattery};
use crate::ui::island_paint::{
    page_domain_colors, paint_earbud_case_glyph, paint_wireless_device_glyph,
};
use crate::ui::theme::{linear_premul, tfont, tfont_w, Surface, TypeRole};
use std::f32::consts::{FRAC_PI_2, TAU};

/// 按无线设备电量区间解析高对比语义色（2.4G 接收器与未知电量使用柔和连接蓝）。
pub(crate) fn wireless_battery_color(
    pct: Option<u8>,
    is_receiver_24g: bool,
    skin: &DesktopSkinPalette,
) -> Color32 {
    wireless_battery_color_with_thresholds(pct, is_receiver_24g, 20, 10, skin)
}

/// 支持用户自定义低电/严重低电双阈值的电量语义色。
pub(crate) fn wireless_battery_color_with_thresholds(
    pct: Option<u8>,
    is_receiver_24g: bool,
    warn_pct: u8,
    critical_pct: u8,
    skin: &DesktopSkinPalette,
) -> Color32 {
    if pct.is_none() || (is_receiver_24g && pct.is_none()) {
        return if skin.is_dark {
            Color32::from_rgb(56, 189, 248) // #38BDF8
        } else {
            Color32::from_rgb(37, 99, 235) // #2563EB
        };
    }
    let warn = warn_pct.clamp(10, 60);
    let crit = critical_pct.clamp(5, warn);
    let p = pct.unwrap_or(0);
    if p >= 50.max(warn) {
        if skin.is_dark {
            Color32::from_rgb(34, 197, 94) // #22C55E
        } else {
            Color32::from_rgb(22, 163, 74) // #16A34A
        }
    } else if p >= warn {
        if skin.is_dark {
            Color32::from_rgb(217, 155, 38) // #D99B26
        } else {
            Color32::from_rgb(184, 125, 20) // #B87D14
        }
    } else if p >= crit {
        if skin.is_dark {
            Color32::from_rgb(249, 115, 22) // #F97316
        } else {
            Color32::from_rgb(234, 88, 12) // #EA580C
        }
    } else if skin.is_dark {
        Color32::from_rgb(239, 68, 68) // #EF4444
    } else {
        Color32::from_rgb(220, 38, 38) // #DC2626
    }
}

/// 绘制 12 点钟起顺时针抗锯齿电量圆环（含圆头端点；`pct == None` 时绘制柔和连接环）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_battery_ring(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    stroke_w: f32,
    pct: Option<u8>,
    track_col: Color32,
    arc_col: Color32,
) {
    let r = radius.max(3.0);
    let sw = stroke_w.max(1.2);
    let Some(p) = pct else {
        painter.circle_stroke(center, r, Stroke::new(sw, arc_col.gamma_multiply(0.72)));
        return;
    };
    let frac = (p.min(100) as f32) / 100.0;
    if frac <= 0.005 {
        painter.circle_stroke(center, r, Stroke::new(sw, track_col));
        return;
    }
    if frac >= 0.995 {
        painter.circle_stroke(center, r, Stroke::new(sw, arc_col));
        return;
    }

    let a0 = -FRAC_PI_2;
    let a1 = a0 + TAU * frac;
    let px = 1.0 / painter.ctx().pixels_per_point().max(0.5);
    let rem_sweep = (a0 + TAU - a1).max(0.0);
    let track_inset = ((0.55 * px) / r).min(rem_sweep * 0.25);
    // 仅在未填充弧段绘制底轨并微收端点，杜绝底轨抗锯齿边缘从彩环外缘及端点透出
    if rem_sweep > track_inset * 2.0 + 0.01 {
        let t0 = a1 + track_inset;
        let t1 = a0 + TAU - track_inset;
        let rem_steps = (((1.0 - frac) * 64.0).ceil() as usize).max(6);
        let rem_pts: Vec<Pos2> = (0..=rem_steps)
            .map(|i| {
                let a = t0 + (t1 - t0) * (i as f32 / rem_steps as f32);
                Pos2::new(center.x + r * a.cos(), center.y + r * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(rem_pts, Stroke::new(sw, track_col)));
    }

    let steps = ((frac * 64.0).ceil() as usize).max(8);
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            Pos2::new(center.x + r * a.cos(), center.y + r * a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(sw, arc_col)));

    // 仅在粗环（> 3pt）补圆头端帽，细环直接使用 epaint 原生羽化端帽杜绝 3×3 凸起亮块
    if sw > 3.0 {
        let cap_r = sw * 0.5;
        let p_start = Pos2::new(center.x + r * a0.cos(), center.y + r * a0.sin());
        let p_end = Pos2::new(center.x + r * a1.cos(), center.y + r * a1.sin());
        painter.circle_filled(p_start, cap_r, arc_col);
        painter.circle_filled(p_end, cap_r, arc_col);
    }
}

/// 纯矢量充电闪电微章（零 `Shape::Text`）。
fn paint_charging_bolt_badge(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    bg: Color32,
    bolt_col: Color32,
) {
    painter.circle_filled(center, r, bg);
    let u = r * 0.78;
    let at = |x: f32, y: f32| Pos2::new(center.x + x * u, center.y + y * u);
    // 上半闪电三角
    painter.add(egui::Shape::convex_polygon(
        vec![at(0.14, -0.78), at(-0.46, 0.08), at(0.08, 0.08)],
        bolt_col,
        Stroke::NONE,
    ));
    // 下半闪电三角
    painter.add(egui::Shape::convex_polygon(
        vec![at(-0.08, -0.08), at(0.46, -0.08), at(-0.14, 0.78)],
        bolt_col,
        Stroke::NONE,
    ));
}

fn device_source_caption(dev: &BtDevice) -> String {
    if let Some(detail) = dev.airpods_detail.as_deref().filter(|s| !s.is_empty()) {
        let prefix = match dev.source {
            BatterySource::AirPodsBle => "AirPods BLE",
            BatterySource::Gatt => "BLE GATT",
            _ => "Fast Pair",
        };
        return format!("{prefix} · {detail}");
    }
    if dev.is_receiver_24g {
        return match (dev.source, dev.battery) {
            (BatterySource::Hid24G, Some(_)) => "2.4G 无线 · HID 电量".to_owned(),
            _ => "2.4G 接收器 · 已连接".to_owned(),
        };
    }
    if dev.kind.is_tws_earbuds() && dev.source == BatterySource::Windows {
        return format!("{} · 蓝牙 · 系统整机电量", dev.kind.label());
    }
    let src = match dev.source {
        BatterySource::Gatt => "蓝牙 · BLE GATT",
        BatterySource::Windows => "蓝牙 · Windows",
        BatterySource::Hid24G => "2.4G · HID",
        BatterySource::AirPodsBle => "蓝牙 · AirPods BLE",
        BatterySource::PhoneLink => "手机连接 (Phone Link)",
        BatterySource::Unknown => "蓝牙",
    };
    format!("{} · {src}", dev.kind.label())
}

fn wireless_surface_card_colors(
    skin: &DesktopSkinPalette,
    dom: &crate::ui::island_paint::PageDomainColors,
) -> (Color32, Color32, Color32) {
    let base_surface = Color32::from_rgb(skin.surface.r(), skin.surface.g(), skin.surface.b());
    let fill = if skin.is_dark {
        linear_premul(
            mix_rgb(base_surface, Color32::WHITE, if skin.is_frosted { 0.10 } else { 0.06 }),
            if skin.is_frosted { 0.44 } else { 0.86 },
        )
    } else if skin.is_frosted {
        linear_premul(Color32::WHITE, 0.56)
    } else {
        dom.card_bg
    };
    let border = linear_premul(
        skin.text_primary,
        if skin.is_dark { 0.14 } else { 0.10 },
    );
    let effective_bg = if skin.is_dark {
        mix_rgb(base_surface, Color32::WHITE, 0.08)
    } else {
        mix_rgb(base_surface, Color32::WHITE, 0.55)
    };
    (fill, border, effective_bg)
}

fn tws_compact_overview_line(tws: &TwsBattery) -> String {
    let mut parts = Vec::with_capacity(3);
    if let Some(l) = tws.left {
        parts.push(format!("L {l}%"));
    }
    if let Some(r) = tws.right {
        parts.push(format!("R {r}%"));
    }
    if let Some(c) = tws.case {
        parts.push(format!("仓 {c}%"));
    }
    parts.join(" · ")
}

/// 为无线设备总览卡片排版设备名称：优先单行依次尝试 `Body → Callout → Caption`（加粗），
/// 仍超出卡片宽度时自动回退到居中两行换行再省略，尽量完整呈现长设备名。
fn layout_wireless_tile_name(
    painter: &egui::Painter,
    name: &str,
    max_w: f32,
    color: Color32,
    s: f32,
) -> std::sync::Arc<egui::Galley> {
    let max_w = max_w.max(40.0);
    for role in [TypeRole::Body, TypeRole::Callout, TypeRole::Caption] {
        let font = tfont_w(Surface::Panel, role, Weight::Bold, s);
        let g = painter.layout_no_wrap(name.to_owned(), font, color);
        if g.size().x <= max_w + 0.5 {
            return g;
        }
    }
    let mut job = egui::text::LayoutJob::single_section(
        name.to_owned(),
        egui::text::TextFormat::simple(
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
            color,
        ),
    );
    job.halign = egui::Align::Center;
    job.wrap.max_width = max_w;
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = false;
    painter.layout_job(job)
}

impl PawPanelState {
    pub(super) fn render_tab_wireless(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let dom = page_domain_colors(PawTab::Wireless, &skin);
        let devices = body
            .settings
            .apply_wireless_device_prefs(super::active_bt_devices(ui.ctx()));

        if let Some(ref focus_id) = self.wireless_focus_id {
            if !devices.iter().any(|d| d.id == *focus_id) {
                self.wireless_focus_id = None;
            }
        }

        if devices.is_empty() {
            self.render_wireless_empty(ui, &skin, &dom, s);
            return;
        }

        let focused_device = if devices.len() == 1 {
            devices.first()
        } else {
            self.wireless_focus_id
                .as_deref()
                .and_then(|id| devices.iter().find(|d| d.id == id))
        };

        if let Some(dev) = focused_device {
            let show_back = devices.len() > 1;
            let mut clear_focus = false;
            self.render_wireless_detail(
                ui,
                dev,
                body.settings,
                &skin,
                &dom,
                show_back,
                s,
                &mut clear_focus,
                out,
            );
            if clear_focus {
                self.wireless_focus_id = None;
                self.current_panel_size_pt = None;
                self.measured_tab_panel_h = None;
                out.animating = true;
            }
        } else {
            if let Some(picked_id) =
                self.render_wireless_overview(ui, &devices, body.settings, &skin, &dom, s)
            {
                self.wireless_focus_id = Some(picked_id);
                self.current_panel_size_pt = None;
                self.measured_tab_panel_h = None;
                out.animating = true;
            }
        }
    }

    fn render_wireless_empty(
        &self,
        ui: &mut egui::Ui,
        skin: &DesktopSkinPalette,
        dom: &crate::ui::island_paint::PageDomainColors,
        s: f32,
    ) {
        let w = ui.available_width();
        let h = 104.0 * s;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        let p = ui.painter();

        let badge_c = Pos2::new(rect.center().x, rect.top() + 30.0 * s);
        let badge_r = 20.0 * s;
        p.circle_filled(badge_c, badge_r, dom.ring_track);
        paint_wireless_device_glyph(p, badge_c, 11.5 * s, BtDeviceKind::Other, dom.accent);

        let title = p.layout_no_wrap(
            "暂未检测到无线设备".to_owned(),
            tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
            skin.text_primary,
        );
        paint_crisp_galley(
            p,
            Pos2::new(rect.center().x - title.size().x * 0.5, badge_c.y + badge_r + 9.0 * s),
            title,
            skin.text_primary,
        );

        let sub = fit_single_line_galley(
            p,
            "连接蓝牙耳机/键鼠或插入 2.4G 接收器后自动显示",
            tfont(Surface::Panel, TypeRole::Footnote, s),
            skin.text_muted,
            (w - 8.0 * s).max(120.0),
        );
        paint_crisp_galley(
            p,
            Pos2::new(rect.center().x - sub.size().x * 0.5, badge_c.y + badge_r + 29.0 * s),
            sub,
            skin.text_muted,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_wireless_detail(
        &self,
        ui: &mut egui::Ui,
        dev: &BtDevice,
        settings: &Settings,
        skin: &DesktopSkinPalette,
        dom: &crate::ui::island_paint::PageDomainColors,
        show_back: bool,
        s: f32,
        clear_focus: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let w = ui.available_width();
        let h = 108.0 * s;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());

        // 多设备进入单设备详情时，左上角放置轻量「‹ 返回」按钮
        let mut back_right = rect.left();
        if show_back {
            let back_h = 20.0 * s;
            let back_galley = ui.painter().layout_no_wrap(
                "‹ 返回".to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                skin.text_secondary,
            );
            let back_w = (back_galley.size().x + 14.0 * s).max(46.0 * s);
            let back_rect = Rect::from_min_size(
                Pos2::new(rect.left(), rect.top()),
                Vec2::new(back_w, back_h),
            );
            back_right = back_rect.right() + 6.0 * s;
            let back_resp = ui
                .interact(
                    back_rect,
                    ui.make_persistent_id("wireless_back_all_btn"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            back_resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "返回")
            });
            if ui.is_rect_visible(back_rect) {
                let hovered = back_resp.hovered() || back_resp.has_focus();
                let pressed = back_resp.is_pointer_button_down_on();
                let draw_r = if pressed { back_rect.shrink(0.5 * s) } else { back_rect };
                let bg = if hovered {
                    skin.hover_fill
                } else if skin.is_dark {
                    mix_rgb(skin.surface, Color32::WHITE, 0.08)
                } else {
                    mix_rgb(skin.surface, Color32::BLACK, 0.05)
                };
                let fg = ensure_contrast_over(
                    if hovered { skin.text_primary } else { skin.text_secondary },
                    bg,
                    4.5,
                );
                ui.painter().rect_filled(draw_r, draw_r.height() * 0.5, bg);
                let g = ui.painter().layout_no_wrap(
                    "‹ 返回".to_owned(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    fg,
                );
                paint_crisp_galley(
                    ui.painter(),
                    draw_r.center() - g.mesh_bounds.center().to_vec2(),
                    g,
                    fg,
                );
            }
            if back_resp.clicked() {
                *clear_focus = true;
            }
        }

        // 真无线分耳/充电仓结构化三环视图（AirPods Continuity / Google Fast Pair / BLE GATT 多实例 BAS）
        if let Some(tws) = dev.tws_battery.filter(|t| t.has_any()) {
            self.paint_tws_split_detail(ui, rect, back_right, dev, tws, settings, skin, dom, s);
            let _ = out;
            return;
        }

        let p = ui.painter();
        let (card_fill, card_border, effective_bg) = wireless_surface_card_colors(skin, dom);
        let card_top = if show_back { rect.top() + 23.0 * s } else { rect.top() + 2.0 * s };
        let card_rect = Rect::from_min_max(
            Pos2::new(rect.left(), card_top),
            Pos2::new(rect.right(), rect.bottom() - 2.0 * s),
        );
        p.rect_filled(card_rect, 11.0 * s, card_fill);
        p.rect_stroke(card_rect, 11.0 * s, Stroke::new(0.85_f32, card_border), StrokeKind::Inside);

        let ring_r = if show_back { 29.0 * s } else { 33.0 * s };
        let ring_sw = if show_back { 4.4 * s } else { 4.8 * s };
        let ring_cy = card_rect.center().y;
        let ring_c = Pos2::new(card_rect.left() + ring_r + 16.0 * s, ring_cy);
        let bat_col = wireless_battery_color_with_thresholds(
            dev.battery,
            dev.is_receiver_24g,
            settings.wireless_warn_pct,
            settings.wireless_critical_pct,
            skin,
        );
        let track_col = linear_premul(
            if skin.is_dark { Color32::WHITE } else { Color32::BLACK },
            if skin.is_dark { 0.14 } else { 0.10 },
        );
        paint_battery_ring(p, ring_c, ring_r, ring_sw, dev.battery, track_col, bat_col);

        let glyph_col = ensure_contrast_over(skin.text_primary, effective_bg, 4.5);
        paint_wireless_device_glyph(p, ring_c, ring_r * 0.56, dev.kind, glyph_col);

        if dev.charging == Some(true) {
            let bolt_c = Pos2::new(ring_c.x + ring_r * 0.72, ring_c.y + ring_r * 0.68);
            let badge_bg = if skin.is_dark {
                Color32::from_rgb(20, 46, 30)
            } else {
                Color32::from_rgb(220, 252, 231)
            };
            let bolt_ink = ensure_contrast_over(
                if skin.is_dark {
                    Color32::from_rgb(74, 222, 128)
                } else {
                    Color32::from_rgb(21, 128, 61)
                },
                badge_bg,
                4.5,
            );
            paint_charging_bolt_badge(p, bolt_c, 7.6 * s, badge_bg, bolt_ink);
        }

        // 右侧信息区（与左侧电量环垂直居中对齐）
        let info_left = ring_c.x + ring_r + 16.0 * s;
        let info_w = (card_rect.right() - info_left - 12.0 * s).max(110.0);
        let primary_ink = ensure_contrast_over(skin.text_primary, effective_bg, 4.5);
        let secondary_ink = ensure_contrast_over(skin.text_secondary, effective_bg, 4.2);

        let name_g = fit_single_line_galley(
            p,
            &dev.name,
            tfont_w(Surface::Panel, TypeRole::Title2, Weight::Semibold, s),
            primary_ink,
            info_w,
        );
        let name_h = name_g.size().y;

        let val_ink = ensure_contrast_over(bat_col, effective_bg, 4.5);
        let val_text = match dev.battery {
            Some(pct) => format!("{pct}%"),
            None => "已连接".to_owned(),
        };
        let val_font = if dev.battery.is_some() {
            tfont(Surface::Panel, TypeRole::Numeral, s)
        } else {
            tfont(Surface::Panel, TypeRole::Title2, s)
        };
        let val_g = p.layout_no_wrap(val_text, val_font, val_ink);
        let val_w = val_g.size().x;
        let val_h = val_g.size().y;

        let meta_caption = device_source_caption(dev);
        let meta_g = fit_single_line_galley(
            p,
            &meta_caption,
            tfont(Surface::Panel, TypeRole::Footnote, s),
            secondary_ink,
            info_w,
        );
        let meta_h = meta_g.size().y;

        let gap_nv = 3.0 * s;
        let gap_vm = 3.0 * s;
        let total_info_h = name_h + gap_nv + val_h + gap_vm + meta_h;
        let top_y = (ring_cy - total_info_h * 0.5).clamp(
            card_rect.top() + 5.0 * s,
            (card_rect.bottom() - total_info_h - 4.0 * s).max(card_rect.top()),
        );
        paint_crisp_galley(p, Pos2::new(info_left, top_y), name_g, primary_ink);

        let val_y = top_y + name_h + gap_nv;
        paint_crisp_galley(p, Pos2::new(info_left, val_y), val_g, val_ink);

        if dev.charging == Some(true) {
            let chg_ink = ensure_contrast_over(
                if skin.is_dark {
                    Color32::from_rgb(74, 222, 128)
                } else {
                    Color32::from_rgb(21, 128, 61)
                },
                effective_bg,
                4.5,
            );
            let chg_g = p.layout_no_wrap(
                "充电中".to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                chg_ink,
            );
            paint_crisp_galley(
                p,
                Pos2::new(
                    info_left + val_w + 7.0 * s,
                    val_y + (val_h - chg_g.size().y) * 0.55,
                ),
                chg_g,
                chg_ink,
            );
        }

        let meta_y = val_y + val_h + gap_vm;
        paint_crisp_galley(p, Pos2::new(info_left, meta_y), meta_g, secondary_ink);

        let _ = out;
    }

    /// 真无线耳机分耳/充电仓三环卡片视图（左耳 · 右耳 · 充电仓），严格适配标准 108pt 详情槽位。
    #[allow(clippy::too_many_arguments)]
    fn paint_tws_split_detail(
        &self,
        ui: &mut egui::Ui,
        rect: Rect,
        title_left: f32,
        dev: &BtDevice,
        tws: TwsBattery,
        settings: &Settings,
        skin: &DesktopSkinPalette,
        dom: &crate::ui::island_paint::PageDomainColors,
        s: f32,
    ) {
        let p = ui.painter();
        let (card_fill, card_border, effective_bg) = wireless_surface_card_colors(skin, dom);
        let primary_ink = ensure_contrast_over(skin.text_primary, effective_bg, 4.5);
        let secondary_ink = ensure_contrast_over(skin.text_secondary, effective_bg, 4.2);

        // 顶部设备标题行（含来源短标）
        let hdr_h = 20.0 * s;
        let src_tag = match dev.source {
            BatterySource::AirPodsBle => "AirPods BLE",
            BatterySource::Gatt => "BLE GATT",
            _ => "Fast Pair",
        };
        let src_g = p.layout_no_wrap(
            src_tag.to_owned(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            secondary_ink,
        );
        let src_w = src_g.size().x + 10.0 * s;
        let src_r = Rect::from_min_size(
            Pos2::new(rect.right() - src_w, rect.top() + 1.5 * s),
            Vec2::new(src_w, 17.0 * s),
        );
        p.rect_filled(src_r, src_r.height() * 0.5, card_fill);
        p.rect_stroke(
            src_r,
            src_r.height() * 0.5,
            Stroke::new(0.75_f32, card_border),
            StrokeKind::Inside,
        );
        paint_crisp_galley(
            p,
            src_r.center() - src_g.mesh_bounds.center().to_vec2(),
            src_g,
            secondary_ink,
        );

        let name_max_w = (src_r.left() - title_left - 8.0 * s).max(80.0 * s);
        let name_g = fit_single_line_galley(
            p,
            &dev.name,
            tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
            primary_ink,
            name_max_w,
        );
        paint_crisp_galley(
            p,
            Pos2::new(title_left, rect.top() + (hdr_h - name_g.size().y) * 0.5),
            name_g,
            primary_ink,
        );

        // 下半区：左耳 / 右耳 / 充电仓 三列等宽圆环卡
        let row_top = rect.top() + hdr_h + 5.0 * s;
        let row_h = (rect.bottom() - row_top - 2.0 * s).max(66.0 * s);
        let gap = 7.0 * s;
        let card_w = ((rect.width() - gap * 2.0) / 3.0).max(74.0 * s);

        let slots: [(&str, Option<u8>, bool, bool); 3] = [
            ("左耳", tws.left, tws.left_charging, false),
            ("右耳", tws.right, tws.right_charging, false),
            ("充电仓", tws.case, tws.case_charging, true),
        ];
        let track_col = linear_premul(
            if skin.is_dark { Color32::WHITE } else { Color32::BLACK },
            if skin.is_dark { 0.14 } else { 0.10 },
        );

        for (i, (label, pct, charging, is_case)) in slots.iter().enumerate() {
            let x = rect.left() + i as f32 * (card_w + gap);
            let tile = Rect::from_min_size(Pos2::new(x, row_top), Vec2::new(card_w, row_h));
            p.rect_filled(tile, 9.5 * s, card_fill);
            p.rect_stroke(tile, 9.5 * s, Stroke::new(0.8_f32, card_border), StrokeKind::Inside);

            let ring_r = 18.5 * s;
            let ring_sw = 3.2 * s;
            let ring_c = Pos2::new(tile.center().x, tile.top() + ring_r + 8.5 * s);
            let bat_col = if pct.is_some() {
                wireless_battery_color_with_thresholds(
                    *pct,
                    false,
                    settings.wireless_warn_pct,
                    settings.wireless_critical_pct,
                    skin,
                )
            } else {
                linear_premul(skin.text_muted, 0.55)
            };
            if pct.is_some() {
                paint_battery_ring(p, ring_c, ring_r, ring_sw, *pct, track_col, bat_col);
            } else {
                p.circle_stroke(ring_c, ring_r, Stroke::new(ring_sw, track_col));
            }

            let glyph_ink = if pct.is_some() {
                primary_ink
            } else {
                linear_premul(secondary_ink, 0.55)
            };
            if *is_case {
                paint_earbud_case_glyph(p, ring_c, ring_r * 0.54, glyph_ink);
            } else {
                paint_wireless_device_glyph(p, ring_c, ring_r * 0.56, dev.kind, glyph_ink);
            }

            if *charging && pct.is_some() {
                let bolt_c = Pos2::new(ring_c.x + ring_r * 0.74, ring_c.y + ring_r * 0.68);
                let badge_bg = if skin.is_dark {
                    Color32::from_rgb(20, 46, 30)
                } else {
                    Color32::from_rgb(220, 252, 231)
                };
                let bolt_ink = ensure_contrast_over(
                    if skin.is_dark {
                        Color32::from_rgb(74, 222, 128)
                    } else {
                        Color32::from_rgb(21, 128, 61)
                    },
                    badge_bg,
                    4.5,
                );
                paint_charging_bolt_badge(p, bolt_c, 5.8 * s, badge_bg, bolt_ink);
            }

            let val_txt = pct.map_or_else(|| "--".to_owned(), |v| format!("{v}%"));
            let val_col = if pct.is_some() {
                ensure_contrast_over(bat_col, effective_bg, 4.5)
            } else {
                secondary_ink
            };
            let val_g = p.layout_no_wrap(
                val_txt,
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                val_col,
            );
            let lbl_g = p.layout_no_wrap(
                (*label).to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                secondary_ink,
            );
            let val_y = ring_c.y + ring_r + 4.5 * s;
            paint_crisp_galley(
                p,
                Pos2::new(tile.center().x - val_g.size().x * 0.5, val_y),
                val_g,
                val_col,
            );
            paint_crisp_galley(
                p,
                Pos2::new(tile.center().x - lbl_g.size().x * 0.5, val_y + 13.5 * s),
                lbl_g,
                secondary_ink,
            );
        }
    }

    fn render_wireless_overview(
        &self,
        ui: &mut egui::Ui,
        devices: &[BtDevice],
        settings: &Settings,
        skin: &DesktopSkinPalette,
        dom: &crate::ui::island_paint::PageDomainColors,
        s: f32,
    ) -> Option<String> {
        let mut clicked_id = None;
        let avail_w = ui.available_width();
        let tile_h = 104.0 * s;
        let (gap, tile_w) = if devices.len() <= 2 {
            let gap = 20.0 * s;
            let slot_w = ((avail_w - gap - 8.0 * s) * 0.5).clamp(72.0 * s, 178.0 * s);
            (gap, slot_w)
        } else if devices.len() == 3 {
            let gap = 8.0 * s;
            let slot_w = ((avail_w - gap * 2.0) / 3.0).clamp(72.0 * s, 108.0 * s);
            (gap, slot_w)
        } else if devices.len() == 4 {
            let gap = 6.0 * s;
            let slot_w = ((avail_w - gap * 3.0) / 4.0).clamp(72.0 * s, 96.0 * s);
            (gap, slot_w)
        } else {
            (6.0 * s, 82.0 * s)
        };

        let render_row = |ui: &mut egui::Ui, picked: &mut Option<String>| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for dev in devices {
                    if self.render_wireless_tile(
                        ui,
                        dev,
                        settings,
                        Vec2::new(tile_w, tile_h),
                        skin,
                        dom,
                        s,
                    ) {
                        *picked = Some(dev.id.clone());
                    }
                }
            });
        };

        if devices.len() <= 4 {
            let total_w = tile_w * devices.len() as f32 + gap * (devices.len().saturating_sub(1) as f32);
            let pad_left = ((avail_w - total_w) * 0.5).max(0.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if pad_left > 0.5 {
                    ui.add_space(pad_left);
                }
                render_row(ui, &mut clicked_id);
            });
        } else {
            let scroll = egui::ScrollArea::horizontal()
                .id_salt("peeko_wireless_overview_scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .max_width(avail_w)
                .show(ui, |ui| {
                    render_row(ui, &mut clicked_id);
                });
            if scroll.content_size.x > scroll.inner_rect.width() + 1.0
                && ui.rect_contains_pointer(scroll.inner_rect)
            {
                super::mark_panel_wheel_owned(ui.ctx());
            }
        }

        clicked_id
    }

    #[allow(clippy::too_many_arguments)]
    fn render_wireless_tile(
        &self,
        ui: &mut egui::Ui,
        dev: &BtDevice,
        settings: &Settings,
        size: Vec2,
        skin: &DesktopSkinPalette,
        dom: &crate::ui::island_paint::PageDomainColors,
        s: f32,
    ) -> bool {
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &dev.name)
        });
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let hovered = resp.hovered() || resp.has_focus();
            let pressed = resp.is_pointer_button_down_on();
            let draw_r = if pressed { rect.shrink(0.6 * s) } else { rect };
            if hovered {
                p.rect_filled(draw_r, 12.0 * s, skin.hover_fill);
            }

            let ring_r = 24.0 * s;
            let ring_sw = 3.8 * s;
            let ring_c = Pos2::new(draw_r.center().x, draw_r.top() + ring_r + 6.0 * s);
            let bat_col = wireless_battery_color_with_thresholds(
                dev.battery,
                dev.is_receiver_24g,
                settings.wireless_warn_pct,
                settings.wireless_critical_pct,
                skin,
            );
            let track_col = if skin.is_dark {
                mix_rgb(dom.card_bg, bat_col, 0.18)
            } else {
                mix_rgb(skin.surface, bat_col, 0.16)
            };
            paint_battery_ring(p, ring_c, ring_r, ring_sw, dev.battery, track_col, bat_col);
            paint_wireless_device_glyph(p, ring_c, ring_r * 0.56, dev.kind, skin.text_primary);

            if dev.charging == Some(true) {
                let bolt_c = Pos2::new(ring_c.x + ring_r * 0.72, ring_c.y + ring_r * 0.68);
                let badge_bg = if skin.is_dark {
                    Color32::from_rgb(20, 46, 30)
                } else {
                    Color32::from_rgb(220, 252, 231)
                };
                let bolt_ink = ensure_contrast_over(
                    if skin.is_dark {
                        Color32::from_rgb(74, 222, 128)
                    } else {
                        Color32::from_rgb(21, 128, 61)
                    },
                    badge_bg,
                    4.5,
                );
                paint_charging_bolt_badge(p, bolt_c, 6.2 * s, badge_bg, bolt_ink);
            }

            let val_y = ring_c.y + ring_r + 6.0 * s;
            let val_ink = ensure_contrast_over(bat_col, skin.surface, 4.5);
            let tws_summary = dev
                .tws_battery
                .filter(|t| t.has_any())
                .map(|t| tws_compact_overview_line(&t))
                .filter(|s| !s.is_empty());
            let (val_text, val_font) = if let Some(line) = tws_summary {
                (line, tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s))
            } else {
                let text = match dev.battery {
                    Some(pct) => format!("{pct}%"),
                    None => "已连接".to_owned(),
                };
                let font = if dev.battery.is_some() {
                    tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s)
                } else {
                    tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s)
                };
                (text, font)
            };
            let val_g = fit_single_line_galley(
                p,
                &val_text,
                val_font,
                val_ink,
                (draw_r.width() - 6.0 * s).max(40.0),
            );
            let val_h = val_g.size().y;
            paint_crisp_galley(
                p,
                Pos2::new(draw_r.center().x - val_g.size().x * 0.5, val_y),
                val_g,
                val_ink,
            );

            let name_y = val_y + val_h + 1.5 * s;
            let name_max_w = (draw_r.width() - 10.0 * s).max(40.0);
            let name_g = layout_wireless_tile_name(p, &dev.name, name_max_w, skin.text_primary, s);
            paint_crisp_galley(
                p,
                Pos2::new(draw_r.center().x - name_g.rect.center().x, name_y),
                name_g,
                skin.text_primary,
            );
        }
        resp.clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::ai_quota::AiProvider;
    use crate::assist::bluetooth::{BatterySource, BtDevice, BtDeviceKind};

    fn sample_bt_device(id: &str, name: &str, kind: BtDeviceKind, battery: Option<u8>) -> BtDevice {
        BtDevice {
            id: id.to_owned(),
            name: name.to_owned(),
            kind,
            battery,
            charging: Some(false),
            connected: true,
            source: BatterySource::Windows,
            is_receiver_24g: kind == BtDeviceKind::Receiver24G,
            updated_unix: 0,
            airpods_detail: None,
            tws_battery: None,
        }
    }

    #[test]
    fn tws_split_detail_renders_left_right_and_case_rings_with_honest_dashes() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut buds = sample_bt_device(
            "bose",
            "Bose Open Earbuds Ultra",
            BtDeviceKind::OpenEar,
            Some(75),
        );
        buds.source = BatterySource::Gatt;
        buds.tws_battery = Some(TwsBattery {
            left: Some(85),
            right: Some(75),
            case: None,
            left_charging: false,
            right_charging: true,
            case_charging: false,
        });
        let panel = PawPanelState::default();
        let settings = Settings::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let skin = active_desktop_skin(ctx);
            let dom = page_domain_colors(PawTab::Wireless, &skin);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(360.0);
                let mut clear_focus = false;
                let mut frame_out = PawFrameOutput::default();
                panel.render_wireless_detail(
                    ui,
                    &buds,
                    &settings,
                    &skin,
                    &dom,
                    false,
                    1.0,
                    &mut clear_focus,
                    &mut frame_out,
                );
            });
        });
        let texts: Vec<String> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        for expected in ["左耳", "右耳", "充电仓", "85%", "75%", "--"] {
            assert!(
                texts.iter().any(|t| t == expected),
                "TWS 三环详情应展示 `{expected}`: {texts:?}"
            );
        }
    }

    #[test]
    fn wireless_detail_renders_top_left_back_button_and_returns_to_overview() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let bose = sample_bt_device("bose", "Bose Open Earbuds Ultra", BtDeviceKind::OpenEar, Some(60));
        let lift = sample_bt_device("lift", "LIFT", BtDeviceKind::Mouse, Some(35));
        let devices = vec![bose.clone(), lift];
        super::super::set_active_bt_devices(&ctx, &devices);

        let panel = PawPanelState::default();
        let settings = Settings::default();
        let mut clear_hit_pos: Option<Pos2> = None;

        let out1 = ctx.run(egui::RawInput::default(), |ctx| {
            let skin = active_desktop_skin(ctx);
            let dom = page_domain_colors(PawTab::Wireless, &skin);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(360.0);
                let mut clear_focus = false;
                let mut frame_out = PawFrameOutput::default();
                panel.render_wireless_detail(
                    ui,
                    &bose,
                    &settings,
                    &skin,
                    &dom,
                    true,
                    1.0,
                    &mut clear_focus,
                    &mut frame_out,
                );
                assert!(!clear_focus);
            });
        });

        // Locate the top-left "‹ 返回" button via text shapes and confirm no "全部设备"
        let mut saw_back = false;
        let mut saw_old_label = false;
        for clipped in &out1.shapes {
            if let egui::Shape::Text(ts) = &clipped.shape {
                let text = ts.galley.text();
                if text.contains("返回") {
                    saw_back = true;
                    assert!(
                        ts.pos.x < 120.0 && ts.pos.y < 40.0,
                        "expected top-left back button, got pos={:?}",
                        ts.pos
                    );
                    clear_hit_pos = Some(Pos2::new(ts.pos.x + 10.0, ts.pos.y + 6.0));
                }
                if text.contains("全部设备") {
                    saw_old_label = true;
                }
            }
        }
        assert!(saw_back, "expected top-left '‹ 返回' button in wireless detail");
        assert!(!saw_old_label, "legacy '‹ 全部设备' pill must be removed");

        // Click the top-left back button -> clear_focus becomes true
        let pos = clear_hit_pos.expect("back button position");
        let click_input = egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut cleared = false;
        let _ = ctx.run(click_input, |ctx| {
            let skin = active_desktop_skin(ctx);
            let dom = page_domain_colors(PawTab::Wireless, &skin);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(360.0);
                let mut frame_out = PawFrameOutput::default();
                panel.render_wireless_detail(
                    ui,
                    &bose,
                    &settings,
                    &skin,
                    &dom,
                    true,
                    1.0,
                    &mut cleared,
                    &mut frame_out,
                );
            });
        });
        assert!(cleared, "clicking top-left '‹ 返回' should clear focus");
    }

    #[test]
    fn all_bluetooth_device_glyphs_and_codex_svg_render_cleanly() {
        let ctx = egui::Context::default();
        let all_kinds = [
            BtDeviceKind::Headphones,
            BtDeviceKind::EarbudsStem,
            BtDeviceKind::EarbudsStemTips,
            BtDeviceKind::Earbuds,
            BtDeviceKind::OpenEar,
            BtDeviceKind::HearingAid,
            BtDeviceKind::Bone,
            BtDeviceKind::Mouse,
            BtDeviceKind::Keyboard,
            BtDeviceKind::Trackpad,
            BtDeviceKind::Pen,
            BtDeviceKind::Presenter,
            BtDeviceKind::Speaker,
            BtDeviceKind::Mic,
            BtDeviceKind::Gamepad,
            BtDeviceKind::JoyCon,
            BtDeviceKind::Watch,
            BtDeviceKind::Band,
            BtDeviceKind::Health,
            BtDeviceKind::Phone,
            BtDeviceKind::Tablet,
            BtDeviceKind::Remote,
            BtDeviceKind::Receiver24G,
            BtDeviceKind::Other,
        ];
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter();
                for (i, kind) in all_kinds.iter().enumerate() {
                    let c = Pos2::new(24.0 + (i % 6) as f32 * 40.0, 24.0 + (i / 6) as f32 * 40.0);
                    paint_wireless_device_glyph(p, c, 6.5, *kind, Color32::from_rgb(20, 24, 31));
                    paint_wireless_device_glyph(p, c, 19.6, *kind, Color32::from_rgb(20, 24, 31));
                }
            });
            // Codex SVG rasterizes cleanly at small dock & capsule sizes (both dark & light ink)
            let tex_small = super::super::ai_quota_tab::provider_logo_texture_tinted(
                ctx,
                AiProvider::Codex,
                13.8,
                Color32::from_rgb(18, 22, 28),
            );
            assert!(tex_small.is_some(), "Codex small logo texture should load");
            let tex_dark_theme = super::super::ai_quota_tab::provider_logo_texture_tinted(
                ctx,
                AiProvider::Codex,
                13.8,
                Color32::from_rgb(218, 224, 234),
            );
            assert!(
                tex_dark_theme.is_some(),
                "Codex dark-theme light-ink logo texture should load"
            );
        });
    }

    #[test]
    fn two_device_wireless_overview_spaces_cards_apart_and_renders_full_name_without_elision() {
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
        let bose = sample_bt_device("bose", "Bose Open Earbuds Ultra", BtDeviceKind::OpenEar, Some(60));
        let lift = sample_bt_device("lift", "LIFT", BtDeviceKind::Mouse, Some(35));
        let devices = vec![bose, lift];
        let panel = PawPanelState::default();

        for panel_w in [320.0_f32, 360.0_f32] {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(panel_w, 140.0))),
                    ..Default::default()
                },
                |ctx| {
                    let skin = active_desktop_skin(ctx);
                    let dom = page_domain_colors(PawTab::Wireless, &skin);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            ui.set_width(panel_w);
                            let settings = Settings::default();
                            let picked = panel.render_wireless_overview(
                                ui,
                                &devices,
                                &settings,
                                &skin,
                                &dom,
                                1.0,
                            );
                            assert!(picked.is_none());
                        });
                },
            );

            let mut flat = Vec::new();
            for entry in &out.shapes {
                flatten(&entry.shape, &mut flat);
            }
            let find_text = |needle: &str| {
                flat.iter().find_map(|s| match s {
                    egui::Shape::Text(t) if t.galley.text() == needle => Some(t),
                    _ => None,
                })
            };

            let bose_txt = find_text("Bose Open Earbuds Ultra")
                .unwrap_or_else(|| panic!("panel_w={panel_w} 应渲染完整设备名 Bose Open Earbuds Ultra"));
            let lift_txt = find_text("LIFT")
                .unwrap_or_else(|| panic!("panel_w={panel_w} 应渲染设备名 LIFT"));
            let pct_bose = find_text("60%").expect("应渲染 60%");
            let pct_lift = find_text("35%").expect("应渲染 35%");

            assert!(
                !bose_txt.galley.elided,
                "panel_w={panel_w} 两设备布局下「Bose Open Earbuds Ultra」不得被省略截断"
            );
            assert!(
                !lift_txt.galley.elided,
                "panel_w={panel_w} 两设备布局下「LIFT」不得被省略截断"
            );

            let bose_r = bose_txt.visual_bounding_rect();
            let lift_r = lift_txt.visual_bounding_rect();
            assert!(
                bose_r.right() + 10.0 <= lift_r.left(),
                "panel_w={panel_w} 两设备名称之间应保留充足间距且零重叠: bose={bose_r:?} lift={lift_r:?}"
            );
            let center_dist = pct_lift.visual_bounding_rect().center().x
                - pct_bose.visual_bounding_rect().center().x;
            assert!(
                center_dist >= 150.0,
                "panel_w={panel_w} 两设备卡片中心间距应拉开至 >=150pt，实际={center_dist:.1}"
            );
        }
    }
}
