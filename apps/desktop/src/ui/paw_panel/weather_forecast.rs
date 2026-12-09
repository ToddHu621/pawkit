use super::weather_theme::WeatherPageTheme;
use super::paint_droplet_glyph;
use crate::care::{HourlyForecastPoint, WeatherDay};
use crate::ui::island_paint;
use crate::ui::theme::{active_drawer_scale, paint_crisp_galley, tfont, tfont_w, Surface, TypeRole, Weight};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, Timelike};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

const DAYS_PER_FORECAST: usize = 7;
const SECTION_HEIGHT: f32 = 110.0;
const CURVE_STEPS_PER_SEGMENT: usize = 12;

fn forecast_day_label(date: NaiveDate, today: NaiveDate) -> &'static str {
    match date.signed_duration_since(today).num_days() {
        0 => "今天",
        1 => "明天",
        _ => ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]
            [date.weekday().num_days_from_monday() as usize],
    }
}

fn temperature_bounds(day: &WeatherDay) -> Option<(f32, f32)> {
    (day.low_c.is_finite() && day.high_c.is_finite() && day.low_c <= day.high_c)
        .then_some((day.low_c, day.high_c))
}

fn paint_daily_precipitation(
    ui: &egui::Ui,
    center: Pos2,
    precipitation: Option<u8>,
    theme: WeatherPageTheme,
    s: f32,
) {
    let painter = ui.painter();
    let Some(percent) = precipitation.filter(|&percent| percent <= 100) else {
        painter.text(
            center,
            Align2::CENTER_CENTER,
            "—",
            tfont(Surface::Panel, TypeRole::Axis, s),
            theme.secondary,
        );
        return;
    };
    let galley = painter.layout_no_wrap(
        format!("{percent}%"),
        tfont_w(Surface::Panel, TypeRole::Axis, Weight::Medium, s),
        theme.precip,
    );
    let left = center.x - (galley.size().x + 7.0 * s) * 0.5;
    paint_droplet_glyph(
        painter,
        Pos2::new(left + 2.4 * s, center.y),
        5.6 * s,
        theme.precip,
    );
    let text = Pos2::new(left + 7.0 * s, center.y - galley.size().y * 0.5);
    paint_crisp_galley(painter, text, galley, theme.precip);
}

/// Fritsch-Carlson 保单调三次 Hermite 样条采样：
/// 1. 曲线严格穿过每一个数据点圆心；
/// 2. 相邻等温平台（如 `26° → 26°`）绝对平直、零过冲不晃动；
/// 3. 升降段柔和顺滑，视觉连贯自然。
fn sample_monotone_curve(points: &[Pos2], steps_per_segment: usize) -> Vec<Pos2> {
    let n = points.len();
    if n <= 1 || steps_per_segment == 0 {
        return points.to_vec();
    }
    if n == 2 {
        let mut out = Vec::with_capacity(steps_per_segment + 1);
        for step in 0..=steps_per_segment {
            let t = step as f32 / steps_per_segment as f32;
            out.push(Pos2::new(
                points[0].x + (points[1].x - points[0].x) * t,
                points[0].y + (points[1].y - points[0].y) * t,
            ));
        }
        return out;
    }

    let mut dx = vec![0.0_f32; n - 1];
    let mut slopes = vec![0.0_f32; n - 1];
    for i in 0..n - 1 {
        let h = (points[i + 1].x - points[i].x).max(1e-4);
        dx[i] = h;
        slopes[i] = (points[i + 1].y - points[i].y) / h;
    }

    let mut tangents = vec![0.0_f32; n];
    tangents[0] = slopes[0];
    tangents[n - 1] = slopes[n - 2];
    for i in 1..n - 1 {
        if slopes[i - 1] * slopes[i] <= 0.0 {
            tangents[i] = 0.0;
        } else {
            let w1 = 2.0 * dx[i] + dx[i - 1];
            let w2 = dx[i] + 2.0 * dx[i - 1];
            tangents[i] = (w1 + w2) / (w1 / slopes[i - 1] + w2 / slopes[i]);
        }
    }

    // 限制端点切线斜率避免首尾翘起
    if tangents[0].signum() != slopes[0].signum() || slopes[0].abs() < 1e-6 {
        tangents[0] = 0.0;
    } else if (tangents[0] / slopes[0]).abs() > 3.0 {
        tangents[0] = 3.0 * slopes[0];
    }
    if tangents[n - 1].signum() != slopes[n - 2].signum() || slopes[n - 2].abs() < 1e-6 {
        tangents[n - 1] = 0.0;
    } else if (tangents[n - 1] / slopes[n - 2]).abs() > 3.0 {
        tangents[n - 1] = 3.0 * slopes[n - 2];
    }

    // Fritsch-Carlson 单调区间收缩，保证段内永不产生极值过冲
    for i in 0..n - 1 {
        if slopes[i].abs() < 1e-6 {
            tangents[i] = 0.0;
            tangents[i + 1] = 0.0;
        } else {
            let a = tangents[i] / slopes[i];
            let b = tangents[i + 1] / slopes[i];
            let norm = a * a + b * b;
            if norm > 9.0 {
                let tau = 3.0 / norm.sqrt();
                tangents[i] = tau * a * slopes[i];
                tangents[i + 1] = tau * b * slopes[i];
            }
        }
    }

    let mut out = Vec::with_capacity((n - 1) * steps_per_segment + 1);
    for i in 0..n - 1 {
        let p0 = points[i];
        let p1 = points[i + 1];
        let h = dx[i];
        let m0 = tangents[i];
        let m1 = tangents[i + 1];
        let start_step = usize::from(i > 0);
        for step in start_step..=steps_per_segment {
            if step == 0 {
                out.push(p0);
            } else if step == steps_per_segment {
                out.push(p1);
            } else {
                let t = step as f32 / steps_per_segment as f32;
                let t2 = t * t;
                let t3 = t2 * t;
                let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
                let h10 = t3 - 2.0 * t2 + t;
                let h01 = -2.0 * t3 + 3.0 * t2;
                let h11 = t3 - t2;
                let x = p0.x + h * t;
                let y = h00 * p0.y + h10 * h * m0 + h01 * p1.y + h11 * h * m1;
                out.push(Pos2::new(x, y));
            }
        }
    }
    out
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

fn paint_temperature_ribbon_and_curves(
    painter: &egui::Painter,
    high_points: &[Pos2],
    low_points: &[Pos2],
    theme: WeatherPageTheme,
    s: f32,
) {
    if high_points.len() < 2 || high_points.len() != low_points.len() {
        return;
    }
    let high_curve = sample_monotone_curve(high_points, CURVE_STEPS_PER_SEGMENT);
    let low_curve = sample_monotone_curve(low_points, CURVE_STEPS_PER_SEGMENT);

    // 柔和暖冷渐变温带：将高温线与低温线自然连成一个完整视觉带
    if high_curve.len() == low_curve.len() && high_curve.len() >= 2 {
        let top_col = with_alpha(theme.high, if theme.is_dark { 42 } else { 32 });
        let bot_col = with_alpha(theme.low, if theme.is_dark { 32 } else { 24 });
        let mut mesh = egui::Mesh::default();
        for (hp, lp) in high_curve.iter().zip(low_curve.iter()) {
            let y_top = hp.y.min(lp.y);
            let y_bot = hp.y.max(lp.y);
            mesh.colored_vertex(Pos2::new(hp.x, y_top), top_col);
            mesh.colored_vertex(Pos2::new(lp.x, y_bot), bot_col);
        }
        for i in 0..high_curve.len() - 1 {
            let base = (i * 2) as u32;
            mesh.add_triangle(base, base + 2, base + 1);
            mesh.add_triangle(base + 1, base + 2, base + 3);
        }
        painter.add(egui::Shape::mesh(mesh));
    }

    // 高低温平滑曲线（严丝合缝穿过每个圆点圆心）
    painter.add(egui::Shape::line(
        high_curve,
        Stroke::new((1.85 * s).max(1.2), theme.high),
    ));
    painter.add(egui::Shape::line(
        low_curve,
        Stroke::new((1.65 * s).max(1.1), theme.low),
    ));
}

fn paint_temperature_nodes(
    painter: &egui::Painter,
    high_pos: Pos2,
    low_pos: Pos2,
    is_today: bool,
    theme: WeatherPageTheme,
    s: f32,
) {
    let halo_bg = if is_today { theme.today_bg } else { theme.surface };
    let high_r = if is_today { 2.9 * s } else { 2.4 * s };
    let low_r = if is_today { 2.6 * s } else { 2.2 * s };

    // 高温实心节点：外圈底色柔边让曲线接口干脆利落
    painter.circle_filled(high_pos, high_r + 1.15 * s, halo_bg);
    painter.circle_filled(high_pos, high_r, theme.high);

    // 低温空心环节点：底色内填 + 清晰冷色环，与高温实心点一目区分
    painter.circle_filled(low_pos, low_r + 0.9 * s, halo_bg);
    painter.circle_stroke(low_pos, low_r, Stroke::new((1.35 * s).max(1.0), theme.low));
}

pub(super) fn render_week_forecast(
    ui: &mut egui::Ui,
    forecast: &[WeatherDay],
    today: NaiveDate,
    theme: WeatherPageTheme,
) {
    let s = active_drawer_scale(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), SECTION_HEIGHT * s),
        Sense::hover(),
    );
    let painter = ui.painter();
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(s, theme.divider),
    );

    let slots: [_; DAYS_PER_FORECAST] = std::array::from_fn(|index| {
        today
            .checked_add_days(Days::new(index as u64))
            .map(|date| (date, forecast.iter().find(|day| day.date == date)))
    });
    if !slots.iter().flatten().any(|(_, data)| data.is_some()) {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "暂无七日预报",
            tfont(Surface::Panel, TypeRole::Callout, s),
            theme.secondary,
        );
        return;
    }

    let col_width = rect.width() / DAYS_PER_FORECAST as f32;
    let today_card = Rect::from_min_max(
        rect.left_top() + Vec2::new(1.5 * s, 4.0 * s),
        Pos2::new(rect.left() + col_width - 1.5 * s, rect.bottom() - 2.0 * s),
    );
    painter.rect(
        today_card,
        6.5 * s,
        theme.today_bg,
        Stroke::new(s, theme.today_border),
        StrokeKind::Inside,
    );

    let bounds = slots
        .iter()
        .flatten()
        .filter_map(|(_, data)| data.and_then(temperature_bounds))
        .fold(None::<(f32, f32)>, |span, (low, high)| {
            Some(span.map_or((low, high), |(min, max)| (min.min(low), max.max(high))))
        });

    // 为上下温度数字留足独立空间，彻底避免与降水行和底边碰撞
    let plot_top = rect.top() + 67.5 * s;
    let plot_bottom = rect.top() + 93.0 * s;
    let temperature_y = |temperature: f32| {
        let Some((min, max)) = bounds else {
            return (plot_top + plot_bottom) * 0.5;
        };
        let raw_span = f64::from(max) - f64::from(min);
        let (scale_min, scale_span) = if raw_span < 4.0 {
            let mid = (f64::from(min) + f64::from(max)) * 0.5;
            (mid - 2.0, 4.0)
        } else {
            (f64::from(min), raw_span)
        };
        let ratio = ((f64::from(temperature) - scale_min) / scale_span).clamp(0.0, 1.0) as f32;
        plot_bottom - ratio * (plot_bottom - plot_top)
    };

    // 先收集 7 天温标坐标（按连续有效日期分段，避免缺失天跨段错连）
    let mut day_points: [Option<(Pos2, Pos2, f32, f32)>; DAYS_PER_FORECAST] = [None; DAYS_PER_FORECAST];
    for (index, slot) in slots.iter().enumerate() {
        let Some((_, data)) = slot else { break };
        let center_x = rect.left() + col_width * (index as f32 + 0.5);
        if let Some((low, high)) = data.and_then(temperature_bounds) {
            let high_pos = Pos2::new(center_x, temperature_y(high));
            let low_pos = Pos2::new(center_x, temperature_y(low));
            day_points[index] = Some((high_pos, low_pos, high, low));
        }
    }

    // 分段绘制温带渐变与高/低温平滑曲线（位于圆点与文字下方）
    let mut run_high: Vec<Pos2> = Vec::with_capacity(DAYS_PER_FORECAST);
    let mut run_low: Vec<Pos2> = Vec::with_capacity(DAYS_PER_FORECAST);
    for entry in day_points {
        if let Some((hp, lp, _, _)) = entry {
            run_high.push(hp);
            run_low.push(lp);
        } else {
            paint_temperature_ribbon_and_curves(painter, &run_high, &run_low, theme, s);
            run_high.clear();
            run_low.clear();
        }
    }
    paint_temperature_ribbon_and_curves(painter, &run_high, &run_low, theme, s);

    // 逐列绘制日期、图标、降水概率、温度圆点与高低温数字
    let day_font = tfont(Surface::Panel, TypeRole::Caption, s);
    let date_font = tfont(Surface::Panel, TypeRole::Axis, s);
    let temperature_font = tfont_w(Surface::Panel, TypeRole::Axis, Weight::Medium, s);
    for (index, slot) in slots.into_iter().enumerate() {
        let Some((date, data)) = slot else { break };
        let center_x = rect.left() + col_width * (index as f32 + 0.5);
        let point = |offset| Pos2::new(center_x, rect.top() + offset * s);
        painter.text(
            point(11.5),
            Align2::CENTER_CENTER,
            forecast_day_label(date, today),
            day_font.clone(),
            if index == 0 {
                theme.accent
            } else {
                theme.primary
            },
        );
        painter.text(
            point(22.5),
            Align2::CENTER_CENTER,
            date.format("%m/%d").to_string(),
            date_font.clone(),
            theme.secondary,
        );
        if let Some(day) = data {
            island_paint::paint_weather_illustration(
                painter,
                point(35.0),
                15.5 * s,
                day.wmo_code,
                true,
                !theme.is_dark,
            );
        }
        paint_daily_precipitation(ui, point(46.0), data.and_then(|day| day.rain_pct), theme, s);

        if let Some((high_pos, low_pos, high, low)) = day_points[index] {
            paint_temperature_nodes(painter, high_pos, low_pos, index == 0, theme, s);
            painter.text(
                high_pos - Vec2::new(0.0, 8.4 * s),
                Align2::CENTER_CENTER,
                format!("{}°", high.round() as i32),
                temperature_font.clone(),
                theme.high,
            );
            painter.text(
                low_pos + Vec2::new(0.0, 8.4 * s),
                Align2::CENTER_CENTER,
                format!("{}°", low.round() as i32),
                temperature_font.clone(),
                theme.low,
            );
        } else {
            painter.text(
                Pos2::new(center_x, (plot_top + plot_bottom) * 0.5),
                Align2::CENTER_CENTER,
                "—",
                temperature_font.clone(),
                theme.secondary,
            );
        }
    }
}

fn format_hourly_label(unix_ts: i64, tz_name: Option<&str>, is_first: bool) -> String {
    if is_first {
        return "现在".into();
    }
    let Some(utc_dt) = DateTime::from_timestamp(unix_ts, 0) else {
        return "--".into();
    };
    let hour = tz_name
        .and_then(|z| z.parse::<chrono_tz::Tz>().ok())
        .map(|zone| utc_dt.with_timezone(&zone).hour())
        .unwrap_or_else(|| utc_dt.with_timezone(&Local).hour());
    format!("{hour:02}时")
}

/// 未来 12 小时逐小时预报（与 7 日预报严格复用同一 `SECTION_HEIGHT * s` 高度槽，支持平滑温度曲线、降水概率、风速提示）。
pub(super) fn render_hourly_forecast(
    ui: &mut egui::Ui,
    hourly: &[HourlyForecastPoint],
    tz_name: Option<&str>,
    theme: WeatherPageTheme,
) {
    let s = active_drawer_scale(ui.ctx());
    let total_h = SECTION_HEIGHT * s;
    let avail_w = ui.available_width().max(120.0);
    if hourly.is_empty() {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, total_h), Sense::hover());
        ui.painter().line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(s, theme.divider),
        );
        let loc = crate::ui::i18n::active_locale(ui.ctx());
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::WeatherHourlyEmpty),
            tfont(Surface::Panel, TypeRole::Callout, s),
            theme.secondary,
        );
        return;
    }

    let count = hourly.len().min(12);
    let points = &hourly[..count];
    let col_w = (avail_w / 6.0).max(46.0 * s);
    let content_w = (col_w * count as f32).max(avail_w);

    egui::ScrollArea::horizontal()
        .id_salt("pawkit_weather_hourly_12h")
        .max_width(avail_w)
        .max_height(total_h)
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(content_w, total_h), Sense::hover());
            let painter = ui.painter();
            painter.line_segment(
                [rect.left_top(), rect.right_top()],
                Stroke::new(s, theme.divider),
            );

            let now_card = Rect::from_min_max(
                rect.left_top() + Vec2::new(1.5 * s, 4.0 * s),
                Pos2::new(rect.left() + col_w - 1.5 * s, rect.bottom() - 4.0 * s),
            );
            painter.rect(
                now_card,
                6.5 * s,
                theme.today_bg,
                Stroke::new(s, theme.today_border),
                StrokeKind::Inside,
            );

            let (min_t, max_t) = points.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.temp_c), hi.max(p.temp_c))
            });
            let plot_top = rect.top() + 67.0 * s;
            let plot_bottom = rect.top() + 88.0 * s;
            let temp_y = |t: f32| {
                let raw_span = (max_t - min_t).max(0.0);
                let (lo, span) = if raw_span < 3.0 {
                    let mid = (min_t + max_t) * 0.5;
                    (mid - 1.5, 3.0)
                } else {
                    (min_t, raw_span)
                };
                let ratio = ((t - lo) / span).clamp(0.0, 1.0);
                plot_bottom - ratio * (plot_bottom - plot_top)
            };

            let coords: Vec<Pos2> = points
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let cx = rect.left() + col_w * (i as f32 + 0.5);
                    Pos2::new(cx, temp_y(p.temp_c))
                })
                .collect();

            if coords.len() >= 2 {
                let curve = sample_monotone_curve(&coords, CURVE_STEPS_PER_SEGMENT);
                let top_col = with_alpha(theme.high, if theme.is_dark { 40 } else { 28 });
                let bot_col = with_alpha(theme.high, 4);
                let mut mesh = egui::Mesh::default();
                for pt in &curve {
                    mesh.colored_vertex(*pt, top_col);
                    mesh.colored_vertex(Pos2::new(pt.x, plot_bottom + 4.0 * s), bot_col);
                }
                for i in 0..curve.len() - 1 {
                    let b = (i * 2) as u32;
                    mesh.add_triangle(b, b + 2, b + 1);
                    mesh.add_triangle(b + 1, b + 2, b + 3);
                }
                painter.add(egui::Shape::mesh(mesh));
                painter.add(egui::Shape::line(
                    curve,
                    Stroke::new((1.8 * s).max(1.2), theme.high),
                ));
            }

            let hr_font = tfont(Surface::Panel, TypeRole::Caption, s);
            let temp_font = tfont_w(Surface::Panel, TypeRole::Axis, Weight::Medium, s);
            for (i, (pt, dot)) in points.iter().zip(coords.iter()).enumerate() {
                let cx = dot.x;
                let col_r = Rect::from_min_max(
                    Pos2::new(rect.left() + col_w * i as f32, rect.top()),
                    Pos2::new(rect.left() + col_w * (i + 1) as f32, rect.bottom()),
                );
                let resp = ui.interact(
                    col_r,
                    ui.id().with(("weather_hr_col", i)),
                    Sense::hover(),
                );
                let col_hovered = resp.hovered();
                if col_hovered && i > 0 {
                    painter.rect_filled(col_r.shrink2(Vec2::new(1.5 * s, 4.0 * s)), 6.0 * s, theme.today_bg);
                }
                let top_lbl = if col_hovered {
                    pt.wind_kmh
                        .map(|w| format!("{w:.0}km/h"))
                        .unwrap_or_else(|| format_hourly_label(pt.unix_ts, tz_name, i == 0))
                } else {
                    format_hourly_label(pt.unix_ts, tz_name, i == 0)
                };
                painter.text(
                    Pos2::new(cx, rect.top() + 14.0 * s),
                    Align2::CENTER_CENTER,
                    top_lbl,
                    hr_font.clone(),
                    if i == 0 || col_hovered { theme.accent } else { theme.primary },
                );
                island_paint::paint_weather_illustration(
                    painter,
                    Pos2::new(cx, rect.top() + 31.0 * s),
                    15.0 * s,
                    pt.wmo_code,
                    true,
                    !theme.is_dark,
                );
                paint_daily_precipitation(
                    ui,
                    Pos2::new(cx, rect.top() + 45.0 * s),
                    pt.rain_pct,
                    theme,
                    s,
                );
                let halo_bg = if i == 0 { theme.today_bg } else { theme.surface };
                let r = if i == 0 { 2.8 * s } else { 2.3 * s };
                painter.circle_filled(*dot, r + 1.0 * s, halo_bg);
                painter.circle_filled(*dot, r, theme.high);
                painter.text(
                    *dot - Vec2::new(0.0, 8.2 * s),
                    Align2::CENTER_CENTER,
                    format!("{}°", pt.temp_c.round() as i32),
                    temp_font.clone(),
                    theme.high,
                );
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DesktopSkinPreset;
    use crate::ui::paw_panel::weather_theme::weather_page_theme;
    use crate::ui::theme::{set_active_drawer_scale, DesktopSkinPalette};

    #[test]
    fn monotone_curve_passes_through_every_dot_without_plateau_overshoot() {
        let pts = vec![
            Pos2::new(20.0, 85.0),
            Pos2::new(70.0, 72.0),
            Pos2::new(120.0, 75.0),
            Pos2::new(170.0, 75.0), // 平段
            Pos2::new(220.0, 70.0),
            Pos2::new(270.0, 66.5),
            Pos2::new(320.0, 66.5), // 平段
        ];
        let sampled = sample_monotone_curve(&pts, CURVE_STEPS_PER_SEGMENT);
        assert_eq!(sampled.len(), (pts.len() - 1) * CURVE_STEPS_PER_SEGMENT + 1);

        // 1. 曲线必须严格经过每一个数据点圆心
        for (idx, expected) in pts.iter().enumerate() {
            let actual = sampled[idx * CURVE_STEPS_PER_SEGMENT];
            assert!(
                (actual.x - expected.x).abs() < 1e-4 && (actual.y - expected.y).abs() < 1e-4,
                "第 {idx} 个点未精准对齐: expected={expected:?}, actual={actual:?}"
            );
        }

        // 2. 等温平台段（第 2→3 段、第 5→6 段）必须绝对平直、零过冲
        for seg in [2usize, 5usize] {
            let base_y = pts[seg].y;
            for step in 0..=CURVE_STEPS_PER_SEGMENT {
                let p = sampled[seg * CURVE_STEPS_PER_SEGMENT + step];
                assert!(
                    (p.y - base_y).abs() < 1e-4,
                    "平段 {seg} 出现过冲抖动: y={} vs base_y={base_y}",
                    p.y
                );
            }
        }

        // 3. 全局不超出起止极值范围
        let min_y = pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let max_y = pts.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
        for p in &sampled {
            assert!(
                p.y >= min_y - 1e-3 && p.y <= max_y + 1e-3,
                "曲线越出数据极值包络: {p:?} not in [{min_y}, {max_y}]"
            );
        }
    }

    #[test]
    fn week_forecast_renders_connected_curves_without_dashed_guides_or_label_overlap() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        let temps = [(22.0, 17.0), (27.0, 19.0), (26.0, 19.0), (26.0, 19.0), (28.0, 21.0), (30.0, 23.0), (30.0, 23.0)];
        let forecast: Vec<WeatherDay> = temps
            .into_iter()
            .enumerate()
            .map(|(i, (high_c, low_c))| WeatherDay {
                date: today.checked_add_days(Days::new(i as u64)).unwrap(),
                high_c,
                low_c,
                wmo_code: 61,
                rain_pct: Some(58),
            })
            .collect();

        for scale in [1.0_f32, 0.65_f32] {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::WarmPorcelain, 570, false);
            let theme = weather_page_theme(DesktopSkinPreset::WarmPorcelain, skin);
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(396.0 * scale, 140.0 * scale))),
                    ..Default::default()
                },
                |ctx| {
                    set_active_drawer_scale(ctx, scale);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            render_week_forecast(ui, &forecast, today, theme);
                        });
                },
            );

            let mut curve_lines = 0usize;
            let mut high_dots: Vec<Pos2> = Vec::new();
            let mut label_rects: Vec<(String, Rect)> = Vec::new();
            for clipped in &out.shapes {
                match &clipped.shape {
                    egui::Shape::Path(path) if path.points.len() == 6 * CURVE_STEPS_PER_SEGMENT + 1 => {
                        curve_lines += 1;
                    }
                    egui::Shape::Circle(circle) if circle.fill == theme.high => {
                        high_dots.push(circle.center);
                    }
                    egui::Shape::Text(text) => {
                        label_rects.push((text.galley.text().to_owned(), text.visual_bounding_rect()));
                    }
                    _ => {}
                }
            }
            assert_eq!(curve_lines, 2, "scale={scale} 应绘制高/低两条完整平滑温度曲线");
            assert_eq!(high_dots.len(), 7, "scale={scale} 应绘制 7 个高温实心圆点");
            // 校验所有 7 天的最高/最低温度标签均位于预报容器内，且与 58% 降水行零碰撞
            let precip_max_y = label_rects
                .iter()
                .filter(|(t, _)| t == "58%")
                .map(|(_, r)| r.max.y)
                .fold(0.0_f32, f32::max);
            for (t, r) in label_rects.iter().filter(|(t, _)| t.ends_with('°')) {
                assert!(
                    r.min.y > precip_max_y,
                    "scale={scale} 温度标签 {t} 与降水行发生碰撞: label_top={} <= precip_bottom={precip_max_y}",
                    r.min.y
                );
                assert!(
                    r.max.y <= SECTION_HEIGHT * scale + 1.5,
                    "scale={scale} 温度标签 {t} 越出 7 日预报下边界: {}",
                    r.max.y
                );
            }
        }
    }

    #[test]
    fn hourly_forecast_renders_12_hours_within_section_height() {
        let base_ts = 1_796_400_000_i64;
        let hourly: Vec<HourlyForecastPoint> = (0..12)
            .map(|i| HourlyForecastPoint {
                unix_ts: base_ts + i * 3600,
                temp_c: 16.0 + (i as f32 * 0.5).sin() * 4.0,
                wmo_code: if i % 3 == 0 { 61 } else { 2 },
                rain_pct: Some(((i * 8) % 90) as u8),
                wind_kmh: Some(11.0),
            })
            .collect();
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::WarmPorcelain, 570, false);
        let theme = weather_page_theme(DesktopSkinPreset::WarmPorcelain, skin);
        let mut measured_h = 0.0_f32;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(396.0, 140.0))),
                ..Default::default()
            },
            |ctx| {
                set_active_drawer_scale(ctx, 1.0);
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let before = ui.cursor().top();
                        render_hourly_forecast(ui, &hourly, Some("Asia/Shanghai"), theme);
                        measured_h = ui.cursor().top() - before;
                    });
            },
        );
        assert!(
            measured_h <= SECTION_HEIGHT + 8.0,
            "12 小时预报高度 {measured_h} 超出统一槽位 {SECTION_HEIGHT}"
        );
    }
}
