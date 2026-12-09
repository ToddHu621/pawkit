//! 天气分页：实况概览、体感/湿度/风速卡、七日预报与日照轨迹子页。

use super::tab_helpers::{
    fit_single_line_galley, mix_tint, paint_empty_illustration, paint_sparkle_4pt,
    render_showcase_empty_card, EmptyIllustration,
};
use super::weather_forecast::{render_hourly_forecast, render_week_forecast};
use super::weather_theme::{weather_page_theme, WeatherPageTheme};
use super::*;
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::island_paint::{self, PageDomainColors};
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};
use std::f32::consts::{FRAC_PI_2, PI};

fn wmo_desc_loc(code: u32, loc: AppLocale) -> &'static str {
    if !loc.is_english() {
        return crate::care::wmo_desc(code);
    }
    match code {
        0 => "Clear",
        1..=3 => "Cloudy",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=64 => "Rain",
        65..=67 => "Heavy Rain",
        71..=77 => "Snow",
        80..=82 => "Showers",
        95..=99 => "Storm",
        _ => "Overcast",
    }
}

#[allow(clippy::too_many_arguments)]
fn weather_pill_btn(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    label: &str,
    weight: Weight,
    height: f32,
    pad_x: f32,
    bg: Color32,
    hover_bg: Color32,
    fg: Color32,
    s: f32,
) -> egui::Response {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, TypeRole::Caption, weight, s),
        fg,
    );
    let w = (g.size().x + pad_x * 2.0).max(height);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::click());
    let _ = id_salt;
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.5 * s) } else { rect };
        let fill = if pressed {
            mix_tint(hover_bg, fg, 0.08)
        } else if resp.hovered() {
            hover_bg
        } else {
            bg
        };
        let opaque_fill = Color32::from_rgb(fill.r(), fill.g(), fill.b());
        ui.painter()
            .rect_filled(draw, draw.height() * 0.5, opaque_fill);
        paint_crisp_galley(
            ui.painter(),
            draw.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
fn render_weather_unavailable_empty_card(
    ui: &mut egui::Ui,
    headline: &str,
    subtitle: &str,
    primary_cta: &str,
    secondary_cta: &str,
    theme: WeatherPageTheme,
    s: f32,
) -> (bool, bool) {
    let skin = active_desktop_skin(ui.ctx());
    let avail_w = ui.available_width().max(120.0);
    let card_h = (106.0 * s).max(84.0);
    let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
    ui.add_space((3.0 * s).max(3.0));

    let inner_w = (card_rect.width() - 22.0 * s).max(60.0);
    paint_empty_illustration(
        ui.painter(),
        Pos2::new(card_rect.center().x, card_rect.top() + 21.0 * s),
        28.0 * s,
        EmptyIllustration::WeatherSunCloud,
        &skin,
        0.0,
    );

    let head_g = fit_single_line_galley(
        ui.painter(),
        headline,
        tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
        skin.text_primary,
        inner_w,
    );
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(
            card_rect.center().x - head_g.size().x * 0.5,
            card_rect.top() + 40.5 * s,
        ),
        head_g,
        skin.text_primary,
    );

    let mut sub_job = LayoutJob::single_section(
        subtitle.to_owned(),
        TextFormat::simple(tfont(Surface::Panel, TypeRole::Footnote, s), skin.text_muted),
    );
    sub_job.wrap.max_width = inner_w;
    sub_job.wrap.max_rows = 2;
    sub_job.wrap.break_anywhere = true;
    let sub_g = ui.painter().layout_job(sub_job);
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(
            card_rect.center().x - sub_g.size().x * 0.5,
            card_rect.top() + 57.0 * s,
        ),
        sub_g,
        skin.text_muted,
    );

    let btn_h = (24.0 * s).clamp(22.5, 28.5);
    let gap = 6.0 * s;
    let max_each_w = ((inner_w - gap) * 0.5).max(40.0);
    let primary_g = fit_single_line_galley(
        ui.painter(),
        primary_cta,
        tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
        skin.text_primary,
        (max_each_w - 16.0 * s).max(28.0),
    );
    let secondary_g = fit_single_line_galley(
        ui.painter(),
        secondary_cta,
        tfont_w(Surface::Panel, TypeRole::Callout, Weight::Regular, s),
        skin.text_secondary,
        (max_each_w - 16.0 * s).max(28.0),
    );
    let min_btn_w = (56.0 * s).min(max_each_w);
    let primary_w = (primary_g.size().x + 20.0 * s).clamp(min_btn_w, max_each_w);
    let secondary_w = (secondary_g.size().x + 18.0 * s).clamp(min_btn_w, max_each_w);
    let total_w = primary_w + gap + secondary_w;
    let start_x = card_rect.center().x - total_w * 0.5;
    let btn_top = card_rect.bottom() - btn_h - (5.0 * s).max(4.0);

    let primary_rect = Rect::from_min_size(Pos2::new(start_x, btn_top), Vec2::new(primary_w, btn_h));
    let primary_resp = ui
        .interact(
            primary_rect,
            ui.id().with(("peeko_empty_cta", "weather_empty")),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    primary_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), primary_cta)
    });
    let p_pressed = primary_resp.is_pointer_button_down_on();
    let p_draw = if p_pressed {
        primary_rect.shrink(0.55 * s)
    } else {
        primary_rect
    };
    let p_bg = if p_pressed {
        mix_tint(skin.neutral_chip_hover, skin.text_primary, 0.08)
    } else if primary_resp.hovered() {
        skin.neutral_chip_hover
    } else {
        skin.neutral_chip
    };
    let p_opaque = Color32::from_rgb(p_bg.r(), p_bg.g(), p_bg.b());
    ui.painter()
        .rect_filled(p_draw, p_draw.height() * 0.5, p_opaque);
    paint_crisp_galley(
        ui.painter(),
        p_draw.center() - primary_g.mesh_bounds.center().to_vec2(),
        primary_g,
        skin.text_primary,
    );

    let secondary_rect = Rect::from_min_size(
        Pos2::new(primary_rect.right() + gap, btn_top),
        Vec2::new(secondary_w, btn_h),
    );
    let secondary_resp = ui
        .interact(
            secondary_rect,
            ui.id()
                .with(("peeko_empty_cta_secondary", "weather_empty_city")),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    secondary_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), secondary_cta)
    });
    let s_pressed = secondary_resp.is_pointer_button_down_on();
    let s_draw = if s_pressed {
        secondary_rect.shrink(0.55 * s)
    } else {
        secondary_rect
    };
    let s_bg = if s_pressed {
        mix_tint(skin.neutral_chip_hover, skin.text_primary, 0.08)
    } else if secondary_resp.hovered() {
        skin.neutral_chip_hover
    } else {
        theme.card_bg
    };
    let s_opaque = Color32::from_rgb(s_bg.r(), s_bg.g(), s_bg.b());
    ui.painter()
        .rect_filled(s_draw, s_draw.height() * 0.5, s_opaque);
    ui.painter().rect_stroke(
        s_draw,
        s_draw.height() * 0.5,
        Stroke::new(1.0_f32, theme.card_border),
        StrokeKind::Inside,
    );
    let s_ink = if secondary_resp.hovered() || secondary_resp.has_focus() {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    paint_crisp_galley(
        ui.painter(),
        s_draw.center() - secondary_g.mesh_bounds.center().to_vec2(),
        secondary_g,
        s_ink,
    );

    (primary_resp.clicked(), secondary_resp.clicked())
}

// ==================== 天气微图标与环境时钟 ====================

fn paint_location_pin_glyph(painter: &egui::Painter, center: Pos2, s: f32, color: Color32, hole: Color32) {
    painter.circle_filled(Pos2::new(center.x, center.y - 1.4 * s), 3.1 * s, color);
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - 2.7 * s, center.y - 0.1 * s),
            Pos2::new(center.x + 2.7 * s, center.y - 0.1 * s),
            Pos2::new(center.x, center.y + 4.0 * s),
        ],
        color,
        Stroke::NONE,
    ));
    painter.circle_filled(Pos2::new(center.x, center.y - 1.4 * s), 1.2 * s, hole);
}

fn paint_thermo_glyph(painter: &egui::Painter, center: Pos2, s: f32, color: Color32) {
    let opaque = Color32::from_rgb(color.r(), color.g(), color.b());
    let stem = Rect::from_center_size(
        Pos2::new(center.x, center.y - 1.8 * s),
        Vec2::new(3.6 * s, 8.2 * s),
    );
    painter.rect_stroke(
        stem,
        1.8 * s,
        Stroke::new((1.1 * s).max(1.0), opaque),
        StrokeKind::Inside,
    );
    painter.circle_filled(Pos2::new(center.x, center.y + 3.2 * s), 2.6 * s, opaque);
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - 2.2 * s),
            Pos2::new(center.x, center.y + 2.0 * s),
        ],
        Stroke::new((1.3 * s).max(1.0), opaque),
    );
}

fn paint_sunrise_glyph(painter: &egui::Painter, center: Pos2, rise_t: f32, s: f32, color: Color32) {
    let horizon_y = center.y + 2.4 * s;
    let sun_cy = horizon_y - (1.2 + 1.8 * rise_t) * s;
    let r = 3.8 * s;
    let pts: Vec<Pos2> = (0..=14)
        .map(|i| {
            let a = PI + PI * (i as f32 / 14.0);
            Pos2::new(center.x + r * a.cos(), sun_cy + r * a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(
        pts,
        Stroke::new((1.3 * s).max(1.0), color),
    ));
    painter.line_segment(
        [
            Pos2::new(center.x - 5.8 * s, horizon_y),
            Pos2::new(center.x + 5.8 * s, horizon_y),
        ],
        Stroke::new((1.2 * s).max(1.0), color),
    );
    for a in [-2.35_f32, -FRAC_PI_2, -0.79] {
        painter.line_segment(
            [
                Pos2::new(center.x + a.cos() * 5.0 * s, sun_cy + a.sin() * 5.0 * s),
                Pos2::new(center.x + a.cos() * 6.5 * s, sun_cy + a.sin() * 6.5 * s),
            ],
            Stroke::new((1.05 * s).max(1.0), color),
        );
    }
}

fn weather_ambient_time(ctx: &egui::Context, active: bool, reduce_motion: bool, now: f64) -> Option<f32> {
    if reduce_motion {
        return None;
    }
    let id = Id::new("peeko_weather_ambient_clock");
    let (mut acc, last) = ctx.data(|d| d.get_temp::<(f64, f64)>(id)).unwrap_or((0.0, now));
    if active {
        acc += (now - last).clamp(0.0, 0.1);
        ctx.request_repaint_after(Duration::from_millis(33));
    }
    ctx.data_mut(|d| d.insert_temp(id, (acc, now)));
    active.then_some(acc as f32)
}

fn paint_wind_glyph(painter: &egui::Painter, center: Pos2, scale: f32, color: Color32) {
    let line = |coordinates: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            coordinates
                .iter()
                .map(|&(x, y)| center + Vec2::new(x * scale, y * scale))
                .collect(),
            Stroke::new(1.0 * scale, color),
        ));
    };
    line(&[(-5.0, -1.6), (1.6, -1.6), (2.9, -2.4), (2.9, -3.4), (2.1, -4.1), (1.0, -4.0)]);
    line(&[(-5.5, 0.6), (3.6, 0.6), (4.7, -0.1), (4.7, -1.1), (4.0, -1.6)]);
    line(&[(-4.0, 2.7), (1.7, 2.7), (2.6, 3.4), (2.5, 4.2), (1.7, 4.7), (0.8, 4.5)]);
}

fn render_weather_metrics(
    ui: &mut egui::Ui,
    card: Rect,
    city: &crate::care::CityWeather,
    sun: &crate::care::SunTimes,
    theme: WeatherPageTheme,
    s: f32,
) -> bool {
    let loc = active_locale(ui.ctx());
    let inner = card.shrink(8.0 * s);
    let divider_y = card.top() + 41.0 * s;
    let solar = Rect::from_min_max(Pos2::new(inner.left(), divider_y), card.right_bottom());
    let response = ui
        .interact(solar, ui.id().with("peeko_weather_solar_entry"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            l_loc(loc, "查看日照轨迹", "View daylight arc"),
        )
    });

    let painter = ui.painter().with_clip_rect(card);
    painter.rect(
        card,
        9.0 * s,
        theme.card_bg,
        Stroke::new(1.0_f32, theme.card_border),
        StrokeKind::Inside,
    );
    painter.line_segment(
        [Pos2::new(inner.left(), divider_y), Pos2::new(inner.right(), divider_y)],
        Stroke::new(1.0_f32, theme.divider),
    );

    let metrics = [
        (l_loc(loc, "体感", "Feels"), format!("{:.0}°", city.apparent_c)),
        (
            l_loc(loc, "湿度", "Humid"),
            city.humidity_pct
                .map_or_else(|| "—".into(), |value| format!("{value}%")),
        ),
        (
            l_loc(loc, "风速", "Wind"),
            city.wind_kmh
                .map_or_else(|| "—".into(), |value| format!("{value:.0} km/h")),
        ),
    ];
    let width = inner.width() / 3.0;
    for (index, (label, value)) in metrics.into_iter().enumerate() {
        let left = inner.left() + width * index as f32;
        let x = left + if index == 0 { 0.0 } else { 7.0 * s };
        let label_y = card.top() + 5.5 * s;
        let icon = Pos2::new(x + 4.0 * s, label_y + 6.0 * s);
        if index > 0 {
            painter.line_segment(
                [Pos2::new(left, label_y), Pos2::new(left, divider_y - 5.0 * s)],
                Stroke::new(1.0_f32, theme.divider),
            );
        }
        match index {
            0 => paint_thermo_glyph(&painter, icon, 0.65 * s, theme.secondary),
            1 => paint_droplet_glyph(&painter, icon, 7.5 * s, theme.secondary),
            _ => paint_wind_glyph(&painter, icon, 0.80 * s, theme.secondary),
        }
        let label = painter.layout_no_wrap(
            label.to_owned(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
            theme.secondary,
        );
        paint_crisp_galley(
            &painter,
            Pos2::new(x + 11.0 * s, label_y),
            label,
            theme.secondary,
        );

        let value_width = (left + width - x - 4.0 * s).max(1.0);
        let (digits, suffix) = value.split_at(value.find(' ').unwrap_or(value.len()));
        let metric = |font_id: FontId| {
            let mut job = LayoutJob::default();
            job.append(
                digits,
                0.0,
                TextFormat::simple(font_id, theme.primary),
            );
            job.append(
                suffix,
                0.0,
                TextFormat::simple(tfont(Surface::Panel, TypeRole::Axis, s), theme.secondary),
            );
            painter.layout_job(job)
        };
        let mut value = metric(tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s));
        if value.size().x > value_width {
            value = metric(tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s));
        }
        if value.size().x > value_width {
            value = metric(tfont(Surface::Panel, TypeRole::Caption, s));
        }
        paint_crisp_galley(
            &painter,
            Pos2::new(x, card.top() + 20.5 * s),
            value,
            theme.primary,
        );
    }

    let solar_y = solar.center().y;
    let half = (inner.width() - 9.0 * s) * 0.5;
    let solar_ink = if response.hovered() || response.has_focus() { theme.primary } else { theme.secondary };
    for (index, (label, when)) in [
        (l_loc(loc, "日出", "Rise"), sun.sunrise),
        (l_loc(loc, "日落", "Set"), sun.sunset),
    ]
    .into_iter()
    .enumerate()
    {
        let x = inner.left() + half * index as f32;
        if index > 0 {
            painter.line_segment(
                [Pos2::new(x - 3.0 * s, solar_y - 4.5 * s), Pos2::new(x - 3.0 * s, solar_y + 4.5 * s)],
                Stroke::new(1.0_f32, theme.divider),
            );
        }
        paint_sunrise_glyph(
            &painter,
            Pos2::new(x + 5.0 * s, solar_y),
            if index == 0 { 0.7 } else { 0.0 },
            0.65 * s,
            theme.accent,
        );
        let label = fit_single_line_galley(
            &painter,
            &format!("{label} {}", sun.format_hm(when)),
            tfont(Surface::Panel, TypeRole::Caption, s),
            solar_ink,
            half - 16.0 * s,
        );
        paint_crisp_galley(
            &painter,
            Pos2::new(x + 13.0 * s, solar_y - label.size().y * 0.5),
            label,
            solar_ink,
        );
    }
    let arrow = Pos2::new(card.right() - 9.0 * s, solar_y);
    painter.add(egui::Shape::line(
        vec![
            arrow + Vec2::new(-1.3 * s, -2.5 * s),
            arrow + Vec2::new(1.3 * s, 0.0),
            arrow + Vec2::new(-1.3 * s, 2.5 * s),
        ],
        Stroke::new(1.0_f32, solar_ink),
    ));
    response.clicked()
}

impl PawPanelState {
    // -----------------------------------------------------------------
    // 1. 天气实况、七日预报与日照详情
    // -----------------------------------------------------------------
    pub(super) fn render_tab_weather(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let loc = active_locale(ui.ctx());
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let theme = weather_page_theme(body.settings.desktop_skin, skin);
        let dom = island_paint::page_domain_colors(PawTab::Weather, &skin);

        if !body.settings.weather_enabled {
            if self.weather_solar_open {
                self.weather_solar_open = false;
                self.measured_tab_panel_h = None;
                self.current_panel_size_pt = None;
            }
            if render_showcase_empty_card(
                ui,
                "weather_disabled",
                EmptyIllustration::WeatherSunCloud,
                l_loc(loc, "实时天气与七日预报", "Live Weather & 7-Day Forecast"),
                l_loc(
                    loc,
                    "支持办公地与家里双城温差对比与日照轨迹",
                    "Compare office & home weather with daylight arc",
                ),
                Some(l_loc(loc, "去开启实时天气", "Enable Weather")),
                true,
                false,
                s,
            ) {
                out.commands
                    .push(StageCommand::OpenSettingsSection(SettingsSection::Weather));
                *close_now = true;
            }
            return;
        }

        if body.weather.office.is_none() && body.weather.home.is_none() {
            use crate::care::WeatherAvailability;

            let automatic = body.settings.office_city.trim().is_empty();
            let status_fallback = body.weather.status_display();
            let unavail_sub = if loc.is_english() && !status_fallback.is_ascii() {
                "Check network or retry syncing"
            } else {
                status_fallback.as_str()
            };
            let (headline, subtitle, action, dashed) = match body.weather.availability {
                WeatherAvailability::Fetching if automatic => (
                    l_loc(loc, "正在自动定位所在城市…", "Locating your city…"),
                    l_loc(
                        loc,
                        "即将呈现当地实时气温与七日趋势",
                        "Loading local temperature & 7-day outlook",
                    ),
                    None,
                    true,
                ),
                WeatherAvailability::Fetching => (
                    l_loc(loc, "正在同步实时天气…", "Syncing live weather…"),
                    l_loc(
                        loc,
                        "正在拉取最新气象、降水与日照趋势",
                        "Fetching conditions, rain & daylight data",
                    ),
                    None,
                    true,
                ),
                WeatherAvailability::Unavailable
                    if body
                        .weather
                        .last_error
                        .as_deref()
                        .is_some_and(|message| message.starts_with("自动定位失败")) =>
                {
                    (
                        l_loc(loc, "自动定位暂未响应", "Auto-location failed"),
                        l_loc(
                            loc,
                            "可重试定位，或在设置中手动指定常驻城市",
                            "Retry location or set your city in Settings",
                        ),
                        Some(l_loc(loc, "重新定位", "Retry")),
                        false,
                    )
                }
                WeatherAvailability::Unavailable => (
                    l_loc(loc, "天气服务暂不可用", "Weather unavailable"),
                    unavail_sub,
                    Some(l_loc(loc, "重试同步", "Retry")),
                    false,
                ),
                _ => (
                    l_loc(loc, "准备获取实时天气", "Ready to fetch weather"),
                    l_loc(
                        loc,
                        "同步后展示体感温度、湿度风速与七日预报",
                        "Sync to view feels-like, humidity, wind & 7-day forecast",
                    ),
                    Some(if automatic {
                        l_loc(loc, "立即定位", "Locate")
                    } else {
                        l_loc(loc, "刷新天气", "Refresh")
                    }),
                    true,
                ),
            };
            if matches!(body.weather.availability, WeatherAvailability::Unavailable) {
                let (retry_clicked, settings_clicked) = render_weather_unavailable_empty_card(
                    ui,
                    headline,
                    subtitle,
                    action.unwrap_or(l_loc(loc, "重试同步", "Retry")),
                    l_loc(loc, "设置城市", "Set City"),
                    theme,
                    s,
                );
                if retry_clicked {
                    out.commands.push(StageCommand::RefreshWeather);
                } else if settings_clicked {
                    out.commands
                        .push(StageCommand::OpenSettingsSection(SettingsSection::Weather));
                    *close_now = true;
                }
            } else if render_showcase_empty_card(
                ui,
                "weather_empty",
                EmptyIllustration::WeatherSunCloud,
                headline,
                subtitle,
                action,
                action.is_some(),
                dashed,
                s,
            ) {
                out.commands.push(StageCommand::RefreshWeather);
            }
            return;
        }

        let office = body.weather.office.as_ref();
        let home = body.weather.home.as_ref();
        let distinct_places = office.zip(home).is_some_and(|(off_w, home_w)| {
            off_w.city != home_w.city || body.weather.office_query != body.weather.home_query
        });
        if !distinct_places {
            self.weather_home = office.is_none();
        }
        let Some(city) = (if self.weather_home {
            home.or(office)
        } else {
            office.or(home)
        }) else {
            return;
        };

        let sun = city.effective_sun_times(body.now);
        let today = city
            .timezone
            .as_deref()
            .unwrap_or(&sun.timezone)
            .parse::<chrono_tz::Tz>()
            .map_or_else(
                |_| body.now.date_naive(),
                |zone| body.now.with_timezone(&zone).date_naive(),
            );
        let is_day = city
            .is_day
            .unwrap_or_else(|| sun.progress(body.now.timestamp()).is_some());
        let now_t = ui.input(|i| i.time);
        let pointer_inside = ui.rect_contains_pointer(ui.max_rect());
        let anim_t = weather_ambient_time(
            ui.ctx(),
            pointer_inside || self.weather_solar_open,
            body.settings.paw_reduce_motion,
            now_t,
        );

        if self.weather_solar_open {
            self.render_weather_solar_subpage(
                ui,
                body,
                city,
                &sun,
                distinct_places,
                &skin,
                &dom,
                now_t,
                anim_t,
                s,
                out,
            );
            return;
        }

        ui.spacing_mut().item_spacing.y = 4.0 * s;
        let (upper, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 77.0 * s), Sense::hover());
        let hero = Rect::from_min_size(upper.min, Vec2::new(upper.width() * 0.43, upper.height()));
        let metrics = Rect::from_min_max(
            Pos2::new(hero.right() + 6.0 * s, upper.top() + 3.0 * s),
            upper.right_bottom() - Vec2::new(0.0, 3.0 * s),
        );
        let today_forecast = city.forecast.iter().find(|day| day.date == today);
        let hero_painter = ui.painter().with_clip_rect(hero);
        let hero_icon_center = Pos2::new(hero.left() + 28.0 * s, hero.top() + 35.0 * s);
        island_paint::paint_weather_hero_ambient_halo(
            &hero_painter,
            hero_icon_center,
            27.0 * s,
            city.wmo_code,
            is_day,
            !theme.is_dark,
        );
        island_paint::paint_weather_illustration_animated(
            &hero_painter,
            hero_icon_center,
            50.0 * s,
            city.wmo_code,
            is_day,
            !theme.is_dark,
            anim_t,
        );

        let text_x = hero.left() + 56.0 * s;
        let text_width = (hero.right() - text_x).max(0.0);
        let mut city_row = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("peeko_weather_city")
                .max_rect(Rect::from_min_size(
                    Pos2::new(text_x, hero.top() + 1.5 * s),
                    Vec2::new(text_width, 16.0 * s),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        city_row.set_clip_rect(hero.intersect(ui.clip_rect()));
        city_row.spacing_mut().item_spacing.x = 2.8 * s;
        let (pin, _) = city_row.allocate_exact_size(Vec2::splat(8.0 * s), Sense::hover());
        island_paint::paint_pin_icon(city_row.painter(), pin.center(), 9.0 * s, theme.secondary);
        let switch = if self.weather_home {
            l_loc(loc, "办公地", "Work")
        } else {
            l_loc(loc, "家里", "Home")
        };
        let mode_lbl = if self.weather_hourly_mode {
            crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::Weather7Days)
        } else {
            crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::Weather12Hours)
        };
        let mode_space = city_row
            .painter()
            .layout_no_wrap(
                mode_lbl.to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                theme.secondary,
            )
            .size()
            .x
            + 10.4 * s;
        let switch_space = if distinct_places {
            city_row
                .painter()
                .layout_no_wrap(
                    switch.to_owned(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    theme.secondary,
                )
                .size()
                .x
                + 10.4 * s
        } else {
            0.0
        };
        let name = fit_single_line_galley(
            city_row.painter(),
            &city.city,
            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
            theme.secondary,
            (city_row.available_width() - switch_space - mode_space).max(24.0 * s),
        );
        let (name_rect, name_resp) = city_row.allocate_exact_size(name.size(), Sense::click());
        let name_resp = name_resp.on_hover_cursor(CursorIcon::PointingHand);
        let name_ink = if name_resp.hovered() {
            theme.primary
        } else {
            theme.secondary
        };
        paint_crisp_galley(city_row.painter(), name_rect.min, name, name_ink);
        if name_resp.clicked() {
            out.commands
                .push(StageCommand::OpenSettingsSection(SettingsSection::Weather));
            *close_now = true;
        }
        if distinct_places {
            let switch_response = weather_pill_btn(
                &mut city_row,
                "weather_sw_place",
                switch,
                Weight::Medium,
                15.5 * s,
                3.8 * s,
                theme.card_bg,
                skin.neutral_chip_hover,
                theme.secondary,
                s,
            );
            switch_response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    ui.is_enabled(),
                    if self.weather_home {
                        l_loc(loc, "切换到办公地天气", "Switch to work weather")
                    } else {
                        l_loc(loc, "切换到家里的天气", "Switch to home weather")
                    },
                )
            });
            if switch_response.clicked() {
                self.weather_home = !self.weather_home;
                ui.ctx().request_repaint();
            }
        }
        let forecast_mode_resp = weather_pill_btn(
            &mut city_row,
            "weather_sw_forecast_mode",
            mode_lbl,
            Weight::Medium,
            15.5 * s,
            3.8 * s,
            if self.weather_hourly_mode {
                theme.today_bg
            } else {
                theme.card_bg
            },
            skin.neutral_chip_hover,
            if self.weather_hourly_mode {
                theme.accent
            } else {
                theme.secondary
            },
            s,
        );
        forecast_mode_resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                ui.is_enabled(),
                if self.weather_hourly_mode {
                    l_loc(loc, "切换到 7 日预报", "Switch to 7-day forecast")
                } else {
                    l_loc(loc, "切换到未来 12 小时预报", "Switch to 12-hour forecast")
                },
            )
        });
        if forecast_mode_resp.clicked() {
            self.weather_hourly_mode = !self.weather_hourly_mode;
            ui.ctx().request_repaint();
        }

        let temp_label = format!("{:.0}°", city.temp_c);
        let condition_label = wmo_desc_loc(city.wmo_code, loc);
        let condition_font = tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s);
        let mut temp = hero_painter.layout_no_wrap(
            temp_label.clone(),
            tfont(Surface::Panel, TypeRole::Display, s),
            theme.primary,
        );
        let natural_condition = hero_painter.layout_no_wrap(
            condition_label.to_owned(), condition_font.clone(), theme.primary,
        );
        let gap = 4.0 * s;
        let side_by_side = temp.size().x + natural_condition.size().x + gap <= text_width;
        let temp_y = hero.top() + 17.5 * s;
        let (condition, condition_pos) = if side_by_side {
            let condition_y = temp_y
                + (temp.mesh_bounds.max.y - natural_condition.mesh_bounds.max.y).max(0.0);
            (natural_condition, Pos2::new(text_x + temp.size().x + gap, condition_y))
        } else {
            temp = fit_single_line_galley(
                &hero_painter,
                &temp_label,
                tfont(Surface::Panel, TypeRole::Numeral, s),
                theme.primary,
                text_width,
            );
            let condition = fit_single_line_galley(
                &hero_painter, condition_label, condition_font, theme.primary, text_width,
            );
            let band_top = hero.top() + 44.0 * s;
            let condition_y = band_top + ((15.0 * s - condition.size().y) * 0.5).max(0.0);
            (condition, Pos2::new(text_x, condition_y))
        };
        paint_crisp_galley(&hero_painter, Pos2::new(text_x, temp_y), temp, theme.primary);
        paint_crisp_galley(&hero_painter, condition_pos, condition, theme.primary);

        if let Some(day) = today_forecast {
            let high = hero_painter.layout_no_wrap(
                format!("↑ {:.0}°", day.high_c),
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                theme.high,
            );
            let low = hero_painter.layout_no_wrap(
                format!("↓ {:.0}°", day.low_c),
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                theme.low,
            );
            let y = hero.bottom() - high.size().y.max(low.size().y) - 1.0 * s;
            let split_x = text_x + high.size().x + 5.0 * s;
            hero_painter.line_segment(
                [Pos2::new(split_x, y + 2.0 * s), Pos2::new(split_x, y + 11.0 * s)],
                Stroke::new(1.0_f32, theme.divider),
            );
            paint_crisp_galley(&hero_painter, Pos2::new(text_x, y), high, theme.high);
            paint_crisp_galley(&hero_painter, Pos2::new(split_x + 5.0 * s, y), low, theme.low);
        }

        if render_weather_metrics(ui, metrics, city, &sun, theme, s) {
            self.weather_solar_open = true;
            self.weather_solar_opened_at = now_t;
            self.measured_tab_panel_h = None;
            self.current_panel_size_pt = None;
            out.animating = true;
            ui.ctx().request_repaint();
        }
        if self.weather_hourly_mode {
            render_hourly_forecast(ui, &city.hourly, city.timezone.as_deref(), theme);
        } else {
            render_week_forecast(ui, &city.forecast, today, theme);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_weather_solar_subpage(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        city: &crate::care::CityWeather,
        sun: &crate::care::SunTimes,
        distinct_places: bool,
        skin: &DesktopSkinPalette,
        dom: &PageDomainColors,
        now_t: f64,
        anim_t: Option<f32>,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let loc = active_locale(ui.ctx());
        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        if !ime_active && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.weather_solar_open = false;
            self.measured_tab_panel_h = None;
            self.current_panel_size_pt = None;
            out.animating = true;
            ui.ctx().request_repaint();
        }

        let slide = if body.settings.paw_reduce_motion {
            1.0
        } else {
            let elapsed = (now_t - self.weather_solar_opened_at).max(0.0) as f32;
            let raw = (elapsed / 1.1).clamp(0.0, 1.0);
            if raw < 1.0 {
                out.animating = true;
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            }
            1.0 - (1.0 - raw).powi(3)
        };

        ui.spacing_mut().item_spacing.y = 4.5 * s;

        // 返回按钮、城市切换与当前地点位于日照图上方。
        split_row(
            ui,
            20.0 * s,
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.0 * s;
                if weather_pill_btn(
                    ui,
                    "weather_solar_back_btn",
                    l_loc(loc, "← 返回", "← Back"),
                    Weight::Medium,
                    19.0 * s,
                    8.0 * s,
                    dom.chip_bg,
                    dom.chip_hover,
                    skin.text_primary,
                    s,
                )
                .clicked()
                {
                    self.weather_solar_open = false;
                    self.measured_tab_panel_h = None;
                    self.current_panel_size_pt = None;
                    out.animating = true;
                    ui.ctx().request_repaint();
                }
                if distinct_places {
                    for (is_home, lbl) in [
                        (false, l_loc(loc, "办公地", "Work")),
                        (true, l_loc(loc, "家里", "Home")),
                    ] {
                        let sel = self.weather_home == is_home;
                        let bg = if sel { dom.accent_pill_bg } else { dom.chip_bg };
                        let fg = if sel { dom.accent_pill_fg } else { skin.text_secondary };
                        if weather_pill_btn(
                            ui,
                            ("solar_city", is_home),
                            lbl,
                            if sel { Weight::Medium } else { Weight::Regular },
                            18.0 * s,
                            7.0 * s,
                            bg,
                            dom.chip_hover,
                            fg,
                            s,
                        )
                        .clicked()
                            && !sel
                        {
                            self.weather_home = is_home;
                            self.weather_solar_opened_at = now_t;
                        }
                    }
                }
            },
            |ui| {
                ui.spacing_mut().item_spacing.x = 3.5 * s;
                let g_city = fit_single_line_galley(
                    ui.painter(),
                    &city.city,
                    tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                    skin.text_secondary,
                    110.0 * s,
                );
                let (cr, _) = ui.allocate_exact_size(g_city.size(), Sense::hover());
                paint_crisp_galley(ui.painter(), cr.min, g_city, skin.text_secondary);
                let (pr, _) = ui.allocate_exact_size(Vec2::new(10.0 * s, 14.0 * s), Sense::hover());
                paint_location_pin_glyph(
                    ui.painter(),
                    pr.center(),
                    s * 0.88,
                    skin.text_muted,
                    skin.surface,
                );
            },
        );

        // 2. 中部双栏：左侧倒计时 + 右侧 60 段正弦天空轨迹
        let avail_w = ui.available_width().max(220.0 * s);
        let body_h = 122.0 * s;
        let left_w = (avail_w * 0.41).clamp(104.0 * s, 152.0 * s);
        let right_w = (avail_w - left_w - 6.0 * s).max(112.0 * s);
        let now_unix = body.now.timestamp();
        let rise_hm = sun.format_hm(sun.sunrise);
        let set_hm = sun.format_hm(sun.sunset);
        let mid_hm = sun.format_hm(sun.midpoint());
        let progress = sun.progress(now_unix);
        let in_today = (sun.day_start..=sun.day_end).contains(&now_unix);
        let sun_gold = if skin.is_dark {
            Color32::from_rgb(0xFF, 0xC4, 0x48)
        } else {
            dom.accent
        };

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;

            // 左栏：倒计时与日出/日落胶囊
            let (l_rect, _) = ui.allocate_exact_size(Vec2::new(left_w, body_h), Sense::hover());
            let painter = ui.painter();
            let (head_txt, big_clock, sub_unit, pill_txt, foot_txt) =
                if in_today && now_unix < sun.sunset {
                    let (title, target_ts, p_txt) = if now_unix < sun.sunrise {
                        (
                            l_loc(loc, "距离日出", "Until Sunrise"),
                            sun.sunrise,
                            format!("{} {rise_hm}", l_loc(loc, "日出", "Rise")),
                        )
                    } else {
                        (
                            l_loc(loc, "距离日落", "Until Sunset"),
                            sun.sunset,
                            format!("{} {set_hm}", l_loc(loc, "日落", "Set")),
                        )
                    };
                    let mins = ((target_ts - now_unix).max(0) + 59) / 60;
                    let foot = progress
                        .map(|p| {
                            if loc.is_english() {
                                format!("{:.0}% daylight elapsed", p * 100.0)
                            } else {
                                format!("日照已过 {:.0}%", p * 100.0)
                            }
                        })
                        .unwrap_or_else(|| l_loc(loc, "即将迎来晨光", "Dawn approaching").into());
                    (
                        title,
                        format!("{:02}:{:02}", mins / 60, mins % 60),
                        l_loc(loc, "小时 : 分钟", "HR : MIN"),
                        p_txt,
                        foot,
                    )
                } else {
                    (
                        l_loc(loc, "今日已日落", "Sun Has Set"),
                        set_hm.clone(),
                        l_loc(loc, "白昼已经结束", "Daylight ended"),
                        format!("{} {rise_hm}", l_loc(loc, "日出", "Rise")),
                        l_loc(loc, "静享夜间时光", "Enjoy the night").into(),
                    )
                };

            let g_head = painter.layout_no_wrap(
                head_txt.into(),
                tfont(Surface::Panel, TypeRole::Callout, s),
                skin.text_secondary,
            );
            paint_crisp_galley(
                painter,
                Pos2::new(l_rect.left() + 2.0 * s, l_rect.top() + 3.0 * s),
                g_head,
                skin.text_secondary,
            );

            let g_big = fit_single_line_galley(
                painter,
                &big_clock,
                tfont(Surface::Panel, TypeRole::Display, s),
                skin.text_primary,
                l_rect.width() - 2.0 * s,
            );
            paint_crisp_galley(
                painter,
                Pos2::new(l_rect.left() + 1.0 * s, l_rect.top() + 18.0 * s),
                g_big,
                skin.text_primary,
            );

            let g_unit = painter.layout_no_wrap(
                sub_unit.into(),
                tfont(Surface::Panel, TypeRole::Footnote, s),
                skin.text_muted,
            );
            paint_crisp_galley(
                painter,
                Pos2::new(l_rect.left() + 2.0 * s, l_rect.top() + 55.0 * s),
                g_unit,
                skin.text_muted,
            );

            let g_pill = painter.layout_no_wrap(
                pill_txt,
                tfont(Surface::Panel, TypeRole::Caption, s),
                sun_gold,
            );
            let pill_r = Rect::from_min_size(
                Pos2::new(l_rect.left() + 1.0 * s, l_rect.top() + 73.0 * s),
                Vec2::new(g_pill.size().x + 14.0 * s, 19.0 * s),
            );
            let pill_fill = mix_tint(
                dom.card_bg,
                Color32::from_rgb(255, 196, 72),
                if skin.is_dark { 0.18 } else { 0.22 },
            );
            painter.rect_filled(
                pill_r,
                pill_r.height() * 0.5,
                Color32::from_rgb(pill_fill.r(), pill_fill.g(), pill_fill.b()),
            );
            paint_crisp_galley(
                painter,
                pill_r.center() - g_pill.mesh_bounds.center().to_vec2(),
                g_pill,
                sun_gold,
            );

            let g_foot = fit_single_line_galley(
                painter,
                &foot_txt,
                tfont(Surface::Panel, TypeRole::Footnote, s),
                skin.text_muted,
                l_rect.width() - 2.0 * s,
            );
            paint_crisp_galley(
                painter,
                Pos2::new(l_rect.left() + 2.0 * s, l_rect.top() + 97.0 * s),
                g_foot,
                skin.text_muted,
            );

            // 右栏：60 段正弦天空弧线 y = horizon - arch_h * sin(PI * pos)
            let (r_rect, _) = ui.allocate_exact_size(Vec2::new(right_w, body_h), Sense::hover());
            let painter = ui.painter();
            let x0 = r_rect.left() + 12.0 * s;
            let x1 = (r_rect.right() - 12.0 * s).max(x0 + 40.0 * s);
            let horizon = r_rect.top() + 82.0 * s;
            let arch_h = 54.0 * s;
            let point =
                |pos: f32| Pos2::new(x0 + pos * (x1 - x0), horizon - arch_h * (PI * pos).sin());
            let shown = progress.map(|p| p * slide);
            let samples = 60usize;
            let track_pts: Vec<Pos2> = (0..=samples)
                .map(|i| point(i as f32 / samples as f32))
                .collect();

            // 弧下天空柔光网格
            let mut sky = egui::Mesh::default();
            for (i, &pt) in track_pts.iter().enumerate() {
                let lit = shown.is_some_and(|p| (i as f32 / samples as f32) <= p);
                let top_col = if lit {
                    sun_gold.gamma_multiply(0.24)
                } else {
                    skin.text_muted.gamma_multiply(0.06)
                };
                sky.colored_vertex(pt, top_col);
                sky.colored_vertex(Pos2::new(pt.x, horizon), Color32::TRANSPARENT);
                if i > 0 {
                    let v = (i as u32) * 2;
                    sky.add_triangle(v - 2, v - 1, v);
                    sky.add_triangle(v - 1, v + 1, v);
                }
            }
            painter.add(egui::Shape::mesh(sky));

            // 未来轨迹细虚线 + 已走过暖金实线
            painter.extend(egui::Shape::dashed_line(
                &track_pts,
                Stroke::new(1.15 * s, skin.text_muted.gamma_multiply(0.42)),
                3.0 * s,
                3.0 * s,
            ));
            if let Some(pos) = shown.filter(|&p| p > 0.002) {
                let target_pt = point(pos);
                let mut lit_pts: Vec<Pos2> = track_pts
                    .iter()
                    .copied()
                    .take_while(|pt| pt.x < target_pt.x)
                    .collect();
                lit_pts.push(target_pt);
                painter.add(egui::Shape::line(
                    lit_pts,
                    Stroke::new((2.0 * s).max(1.3), sun_gold),
                ));
            }

            // 地平线细基准线与三组锚点
            painter.line_segment(
                [
                    Pos2::new(x0 - 8.0 * s, horizon),
                    Pos2::new(x1 + 8.0 * s, horizon),
                ],
                Stroke::new(1.0_f32, skin.hairline),
            );
            for (idx, (pos, lbl, hm)) in [
                (0.0_f32, l_loc(loc, "日出", "Rise"), rise_hm.as_str()),
                (0.5, l_loc(loc, "正午", "Noon"), mid_hm.as_str()),
                (1.0, l_loc(loc, "日落", "Set"), set_hm.as_str()),
            ]
            .into_iter()
            .enumerate()
            {
                let pt = point(pos);
                if idx != 1 {
                    let is_next = (idx == 0 && now_unix < sun.sunrise)
                        || (idx == 2 && now_unix >= sun.sunrise && now_unix < sun.sunset);
                    painter.circle_filled(
                        pt,
                        2.5 * s,
                        if is_next { sun_gold } else { skin.text_muted },
                    );
                } else {
                    painter.line_segment(
                        [
                            Pos2::new(pt.x, pt.y - 3.0 * s),
                            Pos2::new(pt.x, pt.y + 3.0 * s),
                        ],
                        Stroke::new(1.0_f32, skin.text_muted.gamma_multiply(0.5)),
                    );
                }
                let g_l = painter.layout_no_wrap(
                    lbl.into(),
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                    skin.text_muted,
                );
                let g_t = painter.layout_no_wrap(
                    hm.into(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_primary,
                );
                paint_crisp_galley(
                    painter,
                    Pos2::new(pt.x - g_l.size().x * 0.5, horizon + 4.0 * s),
                    g_l,
                    skin.text_muted,
                );
                paint_crisp_galley(
                    painter,
                    Pos2::new(pt.x - g_t.size().x * 0.5, horizon + 18.0 * s),
                    g_t,
                    skin.text_primary,
                );
            }

            // 沿弧线运行的发光太阳，或夜空弯月与闪烁四角星
            if let Some(pos) = shown {
                let sun_pt = point(pos);
                painter.circle_filled(sun_pt, 12.0 * s, sun_gold.gamma_multiply(0.18));
                island_paint::paint_weather_illustration_animated(
                    painter,
                    sun_pt,
                    19.0 * s,
                    0,
                    true,
                    !skin.is_dark,
                    anim_t,
                );
            } else {
                let t_star = anim_t.unwrap_or(0.0);
                let moon_c = Pos2::new((x0 + x1) * 0.5, horizon - arch_h * 0.62);
                let sky_star = if skin.is_dark {
                    Color32::from_rgb(246, 238, 204)
                } else {
                    Color32::from_rgb(104, 124, 212)
                };
                // 弯月插画内部已含近身星芒，此处仅在左右远天点缀两颗远星保持构图通透均衡
                for (i, (dx, dy, sr)) in [
                    (-44.0_f32, -12.0_f32, 2.2_f32),
                    (46.0, -6.0, 1.7),
                ]
                .into_iter()
                .enumerate()
                {
                    let tw = 0.45 + 0.45 * (t_star * 1.9 + i as f32 * 1.8).sin().abs();
                    paint_sparkle_4pt(
                        painter,
                        moon_c + Vec2::new(dx * s, dy * s),
                        sr * s,
                        sky_star.gamma_multiply(tw),
                    );
                }
                island_paint::paint_weather_illustration_animated(
                    painter,
                    moon_c,
                    22.0 * s,
                    0,
                    false,
                    !skin.is_dark,
                    anim_t,
                );
            }
        });

        // 3. 底部 24h 昼夜分布条
        let day_mins = (sun.daylight_secs() / 60).max(0);
        let night_mins = (sun.night_secs() / 60).max(0);
        let bar_block_h = 26.0 * s;
        let (b_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, bar_block_h), Sense::hover());
        let painter = ui.painter();

        let day_len_txt = if loc.is_english() {
            format!("Day {}h {:02}m", day_mins / 60, day_mins % 60)
        } else {
            format!("白昼 {}小时{:02}分", day_mins / 60, day_mins % 60)
        };
        let night_len_txt = if loc.is_english() {
            format!("Night {}h {:02}m", night_mins / 60, night_mins % 60)
        } else {
            format!("夜晚 {}小时{:02}分", night_mins / 60, night_mins % 60)
        };
        let g_day_len = painter.layout_no_wrap(
            day_len_txt,
            tfont(Surface::Panel, TypeRole::Footnote, s),
            skin.text_secondary,
        );
        let g_night_len = painter.layout_no_wrap(
            night_len_txt,
            tfont(Surface::Panel, TypeRole::Footnote, s),
            skin.text_muted,
        );
        paint_crisp_galley(painter, b_rect.min, g_day_len, skin.text_secondary);
        paint_crisp_galley(
            painter,
            Pos2::new(b_rect.right() - g_night_len.size().x, b_rect.top()),
            g_night_len,
            skin.text_muted,
        );

        let track_h = 6.0 * s;
        let track = Rect::from_min_size(
            Pos2::new(b_rect.left(), b_rect.top() + 15.0 * s),
            Vec2::new(b_rect.width(), track_h),
        );
        let night_track = if skin.is_dark {
            Color32::from_rgb(38, 50, 92)
        } else {
            mix_tint(skin.stage_card, skin.sapphire, 0.22)
        };
        painter.rect_filled(track, track_h * 0.5, night_track);

        let sr_f = sun.day_fraction_24h(sun.sunrise);
        let ss_f = sun.day_fraction_24h(sun.sunset);
        let day_seg = Rect::from_min_max(
            Pos2::new(track.left() + track.width() * sr_f, track.top()),
            Pos2::new(track.left() + track.width() * ss_f, track.bottom()),
        );
        if day_seg.is_positive() {
            painter.rect_filled(day_seg, track_h * 0.5, sun_gold);
        }

        if in_today {
            let now_f = sun.day_fraction_24h(now_unix) * slide;
            let nx = track.left() + track.width() * now_f;
            let nc = Pos2::new(nx, track.center().y);
            painter.circle_filled(nc, 4.6 * s, skin.surface);
            painter.circle_filled(nc, 3.2 * s, skin.text_primary);
            let now_lbl = format!("{} {}", l_loc(loc, "现在", "Now"), sun.format_hm(now_unix));
            let g_now = painter.layout_no_wrap(
                now_lbl,
                tfont(Surface::Panel, TypeRole::Caption, s),
                skin.text_primary,
            );
            let min_x = b_rect.left() + 92.0 * s;
            let max_x = (b_rect.right() - 92.0 * s - g_now.size().x).max(min_x);
            let lx = (nx - g_now.size().x * 0.5).clamp(min_x, max_x);
            paint_crisp_galley(painter, Pos2::new(lx, b_rect.top()), g_now, skin.text_primary);
        }
    }
}
