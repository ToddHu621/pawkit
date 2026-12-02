//! 日程分页：7×6 交互月历、当日日程流与本机日程内联新建/编辑表单。

use super::tab_helpers::{
    fit_single_line_galley, island_pill_btn_role, mix_tint, text_edit_wants_focus,
};
use super::*;
use crate::assist::calendar::{
    events_on_day, month_grid, month_start, occurs_on, shift_month, CalendarEvent, CalendarSource,
};
use crate::config::DesktopSkinPreset;
use crate::ui::island_paint::{self, PageDomainColors};
use crate::ui::theme::{linear_premul, linear_scale_alpha, tfont, tfont_w, Surface, TypeRole};
use chrono::{Datelike, NaiveDate, TimeZone};

#[derive(Clone, Copy)]
pub(super) struct CalendarPageTheme {
    pub(super) primary: Color32,
    pub(super) secondary: Color32,
    adjacent: Color32,
    panel: Color32,
    accent: Color32,
    on_selection: Color32,
    pub(super) add_fill: Color32,
    pub(super) add_hover: Color32,
    pub(super) add_ink: Color32,
    line: Color32,
    pub(super) hover: Color32,
    pub(super) badge: Color32,
    use_source_colors: bool,
}

pub(super) fn calendar_page_theme(
    preset: DesktopSkinPreset,
    skin: &DesktopSkinPalette,
) -> CalendarPageTheme {
    use DesktopSkinPreset::*;
    let values = match (preset, island_paint::effective_page_preset(preset, skin)) {
        (ClassicBlack, ClassicBlack) => {
            (0x15131B, 0xF6F4FA, 0xB6B0C0, 0x8F899B, 0xC8B4FF, 0x241B37)
        }
        (FluidCloud, FluidCloud) => (0x122633, 0xF2F9FC, 0xC5D8E2, 0xACBFCA, 0xA6DEFA, 0x102D41),
        (WarmPorcelain, WarmPorcelain) => {
            (0xF8EAD8, 0x352B25, 0x705D50, 0x867467, 0x94432E, 0xFFF9F2)
        }
        (MistMica, MistMica) => (0xF0F6F2, 0x202C27, 0x55695F, 0x6C7C73, 0x21654E, 0xFFFFFF),
        _ => {
            let dom = island_paint::page_domain_colors(PawTab::Calendar, skin);
            let accent = Color32::from_rgb(dom.accent.r(), dom.accent.g(), dom.accent.b());
            let raw_line = mix_tint(dom.card_bg, skin.text_secondary, 0.16);
            let line = Color32::from_rgb(raw_line.r(), raw_line.g(), raw_line.b());
            return CalendarPageTheme {
                primary: skin.text_primary,
                secondary: skin.text_secondary,
                adjacent: skin.text_muted,
                panel: dom.card_bg,
                accent,
                on_selection: ensure_contrast_over(
                    if skin.is_dark {
                        skin.surface
                    } else {
                        Color32::WHITE
                    },
                    accent,
                    4.5,
                ),
                add_fill: dom.accent_pill_bg,
                add_hover: dom.accent_pill_hover,
                add_ink: dom.accent_pill_fg,
                line,
                hover: skin.hover_fill,
                badge: dom.chip_bg,
                use_source_colors: true,
            };
        }
    };
    let rgb = |hex: u32| Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
    let (panel, primary, secondary, adjacent, accent, on_selection) = values;
    let base = rgb(panel);
    let accent = rgb(accent);
    let secondary = rgb(secondary);
    let on_selection = rgb(on_selection);
    let [r, g, b, _] = base.to_array();
    let line_rgb = mix_tint(
        base,
        secondary,
        if preset == FluidCloud { 0.25 } else { 0.16 },
    );
    let hover_rgb = mix_tint(base, accent, 0.13);
    let badge_rgb = mix_tint(base, accent, 0.16);
    CalendarPageTheme {
        primary: rgb(primary),
        secondary,
        adjacent: rgb(adjacent),
        panel: Color32::from_rgba_unmultiplied(
            r,
            g,
            b,
            if preset == FluidCloud { 108 } else { 255 },
        ),
        accent,
        on_selection,
        add_fill: accent,
        add_hover: mix_tint(accent, on_selection, 0.09),
        add_ink: on_selection,
        line: Color32::from_rgb(line_rgb.r(), line_rgb.g(), line_rgb.b()),
        hover: if preset == FluidCloud {
            Color32::from_rgba_unmultiplied(hover_rgb.r(), hover_rgb.g(), hover_rgb.b(), 112)
        } else {
            hover_rgb
        },
        badge: if preset == FluidCloud {
            Color32::from_rgba_unmultiplied(badge_rgb.r(), badge_rgb.g(), badge_rgb.b(), 136)
        } else {
            badge_rgb
        },
        use_source_colors: false,
    }
}

impl CalendarPageTheme {
    fn event_dot(self, source: CalendarSource) -> Color32 {
        if self.use_source_colors {
            calendar_source_color(source)
        } else {
            self.accent
        }
    }
}

fn calendar_label(
    ui: &egui::Ui,
    rect: Rect,
    text: &str,
    role: TypeRole,
    weight: Weight,
    ink: Color32,
    centered: bool,
) {
    let s = active_drawer_scale(ui.ctx());
    let painter = ui.painter();
    let galley = fit_single_line_galley(
        painter,
        text,
        tfont_w(Surface::Panel, role, weight, s),
        ink,
        rect.width(),
    );
    let x = if centered {
        rect.center().x - galley.size().x * 0.5
    } else {
        rect.left()
    };
    paint_crisp_galley(
        painter,
        Pos2::new(x, rect.center().y - galley.size().y * 0.5),
        galley,
        ink,
    );
}

fn calendar_action(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    role: TypeRole,
    theme: CalendarPageTheme,
    s: f32,
) -> egui::Response {
    let hit = ui
        .interact(rect, ui.id().with(label), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    hit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let hover = hit.hovered() || hit.has_focus();
    let ink = if hover { theme.primary } else { theme.secondary };
    if hover {
        ui.painter().rect_filled(rect, 6.0 * s, theme.hover);
    }
    if hit.has_focus() {
        ui.painter()
            .rect_stroke(rect, 6.0 * s, Stroke::new(1.0_f32, ink), StrokeKind::Inside);
    }
    calendar_label(
        ui,
        rect.shrink2(Vec2::new(2.0 * s, 0.0)),
        label,
        role,
        Weight::Medium,
        ink,
        true,
    );
    hit
}

fn empty_calendar_art(ctx: &egui::Context) -> egui::TextureHandle {
    let id = Id::new("pawkit_calendar_empty_art");
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }
    let art = image::load_from_memory(include_bytes!("../../../../../resources/calendar-empty.webp"))
        .expect("embedded calendar artwork is a WebP image");
    let art = art.thumbnail(256, 256).into_rgba8();
    let pixels = ColorImage::from_rgba_unmultiplied(
        [art.width() as usize, art.height() as usize],
        art.as_raw(),
    );
    let texture = ctx.load_texture("pawkit-calendar-empty", pixels, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

fn calendar_time_span(event: &CalendarEvent) -> String {
    let start = event.short_time();
    if event.all_day {
        return start;
    }
    event
        .end_unix
        .and_then(|end| DateTime::from_timestamp(end, 0))
        .map(|end| format!("{start} – {}", end.with_timezone(&Local).format("%H:%M")))
        .unwrap_or(start)
}

// ==================== 本机日程全页编辑器状态 ====================

const CALENDAR_COMPOSER_DRAFT_ID: &str = "peeko_calendar_composer_draft";

const REMIND_CHIPS: [(&str, Option<u32>); 5] = [
    ("不提醒", None),
    ("准时", Some(0)),
    ("提前5分", Some(5)),
    ("提前15分", Some(15)),
    ("提前30分", Some(30)),
];

fn snap_remind_chip(mins: Option<u32>) -> Option<u32> {
    match mins {
        None => None,
        Some(0) => Some(0),
        Some(1..=9) => Some(5),
        Some(10..=22) => Some(15),
        Some(_) => Some(30),
    }
}

pub(super) fn is_calendar_composer_editing(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID))
            .is_some_and(|draft| draft.uid.is_some())
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComposerPickerKind {
    StartDate,
    EndDate,
    StartTime,
    EndTime,
}

#[derive(Clone, Copy, Debug)]
struct ComposerPickerState {
    kind: ComposerPickerKind,
    view_month: NaiveDate,
    draft_hour: u32,
    draft_minute: u32,
    hour_drag_acc: f32,
    minute_drag_acc: f32,
}

#[derive(Clone, Debug, Default)]
struct CalendarComposerDraft {
    uid: Option<String>,
    title: String,
    start_date: String,
    end_date: String,
    start_hm: String,
    end_hm: String,
    remind_mins: Option<u32>,
    location: String,
    confirm_delete: bool,
    focus_title_once: bool,
    picker: Option<ComposerPickerState>,
}

impl CalendarComposerDraft {
    fn for_new(now: DateTime<Local>, day: NaiveDate, default_remind: u32) -> Self {
        let total_mins = now.hour() * 60 + now.minute();
        let rounded_start = (((total_mins / 30) + 1) * 30).min(22 * 60 + 30);
        let rounded_end = (rounded_start + 60).min(23 * 60 + 59);
        let ymd = day.format("%Y-%m-%d").to_string();
        let remind_mins = if default_remind == 0 {
            None
        } else {
            snap_remind_chip(Some(default_remind))
        };
        Self {
            uid: None,
            title: String::new(),
            start_date: ymd.clone(),
            end_date: ymd,
            start_hm: format!("{:02}:{:02}", rounded_start / 60, rounded_start % 60),
            end_hm: format!("{:02}:{:02}", rounded_end / 60, rounded_end % 60),
            remind_mins,
            location: String::new(),
            confirm_delete: false,
            focus_title_once: true,
            picker: None,
        }
    }

    fn for_event(ev: &CalendarEvent, fallback_day: NaiveDate) -> Self {
        let start_dt = DateTime::from_timestamp(ev.start_unix, 0).map(|dt| dt.with_timezone(&Local));
        let start_day = start_dt.map(|dt| dt.date_naive()).unwrap_or(fallback_day);
        let end_day = if ev.all_day {
            ev.end_unix
                .and_then(|ts| DateTime::from_timestamp(ts.saturating_sub(1), 0))
                .map(|dt| dt.with_timezone(&Local).date_naive())
                .unwrap_or(start_day)
                .max(start_day)
        } else {
            ev.end_unix
                .and_then(|ts| DateTime::from_timestamp(ts, 0))
                .map(|dt| dt.with_timezone(&Local).date_naive())
                .unwrap_or(start_day)
                .max(start_day)
        };
        let start_hm = if ev.all_day {
            "09:00".into()
        } else {
            start_dt
                .map(|dt| dt.format("%H:%M").to_string())
                .unwrap_or_else(|| "09:30".into())
        };
        let end_hm = if ev.all_day {
            "10:00".into()
        } else {
            ev.end_unix
                .and_then(|ts| DateTime::from_timestamp(ts, 0))
                .map(|dt| dt.with_timezone(&Local).format("%H:%M").to_string())
                .unwrap_or_else(|| "10:30".into())
        };
        Self {
            uid: Some(ev.uid.clone()),
            title: ev.title.clone(),
            start_date: start_day.format("%Y-%m-%d").to_string(),
            end_date: end_day.format("%Y-%m-%d").to_string(),
            start_hm,
            end_hm,
            remind_mins: snap_remind_chip(ev.reminder_mins),
            location: ev.location.clone(),
            confirm_delete: false,
            focus_title_once: true,
            picker: None,
        }
    }
}

fn parse_ymd_or_fallback(raw: &str, fallback: NaiveDate) -> NaiveDate {
    let mut normalized = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        match ch {
            '０'..='９' => {
                let digit = (ch as u32 - '０' as u32) as u8;
                normalized.push((b'0' + digit) as char);
            }
            '-' | '－' | '/' | '／' | '.' | '．' | '年' | '月' => normalized.push('-'),
            '日' | '号' => {}
            _ => normalized.push(ch),
        }
    }
    let cleaned = normalized.trim();
    if cleaned.is_empty() {
        return fallback;
    }
    let parts: Vec<&str> = cleaned.split('-').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [ys, ms, ds] => {
            if let (Ok(mut y), Ok(m), Ok(d)) = (
                ys.trim().parse::<i32>(),
                ms.trim().parse::<u32>(),
                ds.trim().parse::<u32>(),
            ) {
                if (0..=99).contains(&y) {
                    y += 2000;
                }
                return NaiveDate::from_ymd_opt(y, m, d).unwrap_or(fallback);
            }
        }
        [ms, ds] => {
            if let (Ok(m), Ok(d)) = (ms.trim().parse::<u32>(), ds.trim().parse::<u32>()) {
                return NaiveDate::from_ymd_opt(fallback.year(), m, d).unwrap_or(fallback);
            }
        }
        [digits] if digits.chars().all(|c| c.is_ascii_digit()) => match digits.len() {
            8 => {
                if let (Ok(y), Ok(m), Ok(d)) = (
                    digits[0..4].parse::<i32>(),
                    digits[4..6].parse::<u32>(),
                    digits[6..8].parse::<u32>(),
                ) {
                    return NaiveDate::from_ymd_opt(y, m, d).unwrap_or(fallback);
                }
            }
            4 => {
                if let (Ok(m), Ok(d)) = (digits[0..2].parse::<u32>(), digits[2..4].parse::<u32>()) {
                    return NaiveDate::from_ymd_opt(fallback.year(), m, d).unwrap_or(fallback);
                }
            }
            _ => {}
        },
        _ => {}
    }
    fallback
}

fn paint_mini_calendar_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let sw = (size * 0.10).clamp(0.9, 1.25);
    let body = Rect::from_center_size(
        center + Vec2::new(0.0, size * 0.06),
        Vec2::new(size * 0.84, size * 0.74),
    );
    painter.rect_stroke(body, size * 0.16, Stroke::new(sw, color), StrokeKind::Middle);
    let bar_y = body.top() + body.height() * 0.34;
    painter.line_segment(
        [Pos2::new(body.left(), bar_y), Pos2::new(body.right(), bar_y)],
        Stroke::new(sw, color),
    );
    let pin_top = body.top() - size * 0.15;
    let pin_bot = body.top() + size * 0.08;
    for frac in [0.28_f32, 0.72_f32] {
        let px = body.left() + body.width() * frac;
        painter.line_segment(
            [Pos2::new(px, pin_top), Pos2::new(px, pin_bot)],
            Stroke::new(sw, color),
        );
    }
}

fn paint_mini_clock_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let sw = (size * 0.10).clamp(0.9, 1.25);
    let r = size * 0.42;
    painter.circle_stroke(center, r, Stroke::new(sw, color));
    painter.line_segment(
        [center, Pos2::new(center.x, center.y - r * 0.56)],
        Stroke::new(sw, color),
    );
    painter.line_segment(
        [center, Pos2::new(center.x + r * 0.46, center.y + r * 0.16)],
        Stroke::new(sw, color),
    );
}

fn parse_hm_clamped(raw: &str, fallback_h: u32, fallback_m: u32) -> (u32, u32) {
    let mut normalized = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        match ch {
            '０'..='９' => {
                let digit = (ch as u32 - '０' as u32) as u8;
                normalized.push((b'0' + digit) as char);
            }
            '：' | '.' | '点' | '时' => normalized.push(':'),
            _ => normalized.push(ch),
        }
    }
    let cleaned = normalized.trim().trim_end_matches('分').trim();
    if cleaned.is_empty() {
        return (fallback_h, fallback_m);
    }
    if let Some((hs, ms)) = cleaned.split_once(':') {
        let hs = hs.trim();
        let ms = ms.trim();
        if let Ok(h) = hs.parse::<u32>() {
            if ms.is_empty() {
                return (h.min(23), 0);
            }
            if let Ok(m) = ms.parse::<u32>() {
                return (h.min(23), m.min(59));
            }
        }
        return (fallback_h, fallback_m);
    }
    if cleaned.chars().all(|c| c.is_ascii_digit()) {
        match cleaned.len() {
            1 | 2 => {
                if let Ok(h) = cleaned.parse::<u32>() {
                    return (h.min(23), 0);
                }
            }
            3 => {
                if let (Ok(h), Ok(m)) =
                    (cleaned[0..1].parse::<u32>(), cleaned[1..3].parse::<u32>())
                {
                    return (h.min(23), m.min(59));
                }
            }
            4 => {
                if let (Ok(h), Ok(m)) =
                    (cleaned[0..2].parse::<u32>(), cleaned[2..4].parse::<u32>())
                {
                    return (h.min(23), m.min(59));
                }
            }
            _ => {}
        }
    }
    (fallback_h, fallback_m)
}

fn local_day_hms_ts(day: NaiveDate, h: u32, m: u32) -> i64 {
    day.and_hms_opt(h.min(23), m.min(59), 0)
        .and_then(|ndt| {
            Local
                .from_local_datetime(&ndt)
                .earliest()
                .or_else(|| Local.from_local_datetime(&ndt).latest())
        })
        .map(|dt| dt.timestamp())
        .unwrap_or(0)
}

fn calendar_source_color(source: CalendarSource) -> Color32 {
    match source {
        CalendarSource::LocalJson => Color32::from_rgb(0x30, 0xD1, 0x58),
        CalendarSource::SubscribedIcs => Color32::from_rgb(0x52, 0xA2, 0xFF),
        CalendarSource::CalDav => Color32::from_rgb(0x9A, 0x7B, 0xFF),
        CalendarSource::LocalIcs => Color32::from_rgb(0xFF, 0xC4, 0x3D),
    }
}

fn event_has_ended(ev: &CalendarEvent, now_unix: i64) -> bool {
    let end = ev.end_unix.unwrap_or(if ev.all_day {
        ev.start_unix + 86_400
    } else {
        ev.start_unix + 1800
    });
    end <= now_unix
}

impl PawPanelState {
    pub(super) fn toggle_calendar_composer(
        &mut self,
        ctx: &egui::Context,
        now: DateTime<Local>,
        settings: &Settings,
        out: &mut PawFrameOutput,
    ) {
        let draft_id = Id::new(CALENDAR_COMPOSER_DRAFT_ID);
        if self.calendar_composer_open {
            self.calendar_composer_open = false;
            ctx.data_mut(|d| d.remove::<CalendarComposerDraft>(draft_id));
        } else {
            if !settings.calendar_enabled {
                out.commands.push(StageCommand::SetCalendarEnabled(true));
            }
            let day = self
                .calendar_selected_day
                .unwrap_or_else(|| now.date_naive());
            let draft = CalendarComposerDraft::for_new(now, day, settings.calendar_remind_mins);
            ctx.data_mut(|d| d.insert_temp(draft_id, draft));
            self.calendar_composer_open = true;
        }
    }

    pub(super) fn render_tab_calendar(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        _close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let theme = calendar_page_theme(body.settings.desktop_skin, &skin);
        let today = body.now.date_naive();
        let mut selected = self.calendar_selected_day.unwrap_or(today);
        let mut month = self
            .calendar_view_month
            .unwrap_or_else(|| month_start(selected));
        let all_events = body.calendar.map(|c| c.events.as_slice()).unwrap_or(&[]);
        let draft_id = Id::new(CALENDAR_COMPOSER_DRAFT_ID);

        let (layout, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 146.0 * s), Sense::hover());

        if self.calendar_composer_open {
            out.editing_text = true;
            self.calendar_selected_day = Some(selected);
            self.calendar_view_month = Some(month);

            ui.painter().rect_filled(layout, 11.0 * s, theme.panel);
            ui.painter().rect_stroke(
                layout,
                11.0 * s,
                Stroke::new(1.0_f32, theme.line),
                StrokeKind::Inside,
            );
            let inner = layout.shrink2(Vec2::new(10.0 * s, 5.5 * s));
            let active_clip = ui.clip_rect().intersect(inner);
            let mut pane = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("calendar_full_composer")
                    .max_rect(inner)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            pane.set_clip_rect(active_clip);

            let mut composer_skin = skin;
            composer_skin.text_primary = theme.primary;
            composer_skin.text_secondary = theme.secondary;
            composer_skin.text_muted = theme.adjacent;
            let mut dom = island_paint::page_domain_colors(PawTab::Calendar, &skin);
            dom.accent = theme.accent;
            dom.accent_pill_bg = theme.add_fill;
            dom.accent_pill_hover = theme.add_hover;
            dom.accent_pill_fg = theme.add_ink;
            dom.card_bg = mix_tint(theme.panel, theme.badge, 0.42);
            dom.chip_bg = theme.badge;
            dom.chip_hover = theme.hover;

            self.render_calendar_full_composer(
                &mut pane,
                today,
                selected,
                &composer_skin,
                theme,
                &dom,
                s,
                draft_id,
                out,
            );
            return;
        }

        ui.ctx()
            .data_mut(|d| d.remove::<CalendarComposerDraft>(draft_id));

        let left = Rect::from_min_max(
            layout.min,
            Pos2::new(layout.left() + layout.width() * 0.37, layout.bottom()),
        );
        let right =
            Rect::from_min_max(Pos2::new(left.right() + 8.0 * s, layout.top()), layout.max);
        let date_clicked = render_calendar_month(
            ui,
            left,
            &mut month,
            &mut selected,
            today,
            all_events,
            theme,
            s,
        );
        if date_clicked {
            self.calendar_show_ended = selected < today;
        }
        self.calendar_selected_day = Some(selected);
        self.calendar_view_month = Some(month);

        ui.painter().rect_filled(right, 11.0 * s, theme.panel);
        ui.painter().rect_stroke(
            right,
            11.0 * s,
            Stroke::new(1.0_f32, theme.line),
            StrokeKind::Inside,
        );
        let inner = right.shrink2(Vec2::new(9.0 * s, 6.0 * s));
        let active_clip = ui.clip_rect().intersect(inner);
        let mut pane = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("calendar_agenda")
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        pane.set_clip_rect(active_clip);

        self.render_calendar_agenda(
            &mut pane, inner, body, all_events, selected, month, theme, s, draft_id, out,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_calendar_full_composer(
        &mut self,
        ui: &mut egui::Ui,
        today: NaiveDate,
        selected_day: NaiveDate,
        skin: &DesktopSkinPalette,
        theme: CalendarPageTheme,
        dom: &PageDomainColors,
        s: f32,
        draft_id: Id,
        out: &mut PawFrameOutput,
    ) {
        let mut draft = ui
            .ctx()
            .data(|d| d.get_temp::<CalendarComposerDraft>(draft_id))
            .unwrap_or_else(|| {
                let ymd = selected_day.format("%Y-%m-%d").to_string();
                CalendarComposerDraft {
                    start_date: ymd.clone(),
                    end_date: ymd,
                    start_hm: "09:30".into(),
                    end_hm: "10:30".into(),
                    focus_title_once: true,
                    ..Default::default()
                }
            });

        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        let label_w = 32.0 * s;
        let label_gap = 4.0 * s;
        let opaque_accent = Color32::from_rgb(dom.accent.r(), dom.accent.g(), dom.accent.b());
        let idle_stroke = mix_rgb(dom.card_bg, theme.line, 0.75);
        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        let enter_pressed = !ime_active && ui.input(|i| i.key_pressed(Key::Enter));
        let can_save_title = !draft.title.trim().is_empty();

        let mut do_save = false;
        let mut do_cancel = false;
        let mut do_delete = false;

        if !ime_active && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            if draft.picker.is_some() {
                draft.picker = None;
            } else {
                do_cancel = true;
            }
        }

        if let Some(mut picker) = draft.picker {
            let keep_open = match picker.kind {
                ComposerPickerKind::StartDate | ComposerPickerKind::EndDate => {
                    render_composer_date_picker(
                        ui,
                        &mut draft,
                        &mut picker,
                        today,
                        selected_day,
                        skin,
                        theme,
                        dom,
                        opaque_accent,
                        idle_stroke,
                        s,
                    )
                }
                ComposerPickerKind::StartTime | ComposerPickerKind::EndTime => {
                    render_composer_time_wheel_picker(
                        ui,
                        &mut draft,
                        &mut picker,
                        selected_day,
                        enter_pressed,
                        skin,
                        theme,
                        dom,
                        opaque_accent,
                        idle_stroke,
                        s,
                    )
                }
            };
            draft.picker = if keep_open { Some(picker) } else { None };
            ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
            return;
        }

        let paint_row_label = |ui: &egui::Ui, row_rect: Rect, text: &str| {
            let lbl_rect = Rect::from_min_size(row_rect.min, Vec2::new(label_w, row_rect.height()));
            calendar_label(
                ui,
                lbl_rect,
                text,
                TypeRole::Footnote,
                Weight::Regular,
                theme.secondary,
                false,
            );
        };

        let open_picker =
            |ui: &egui::Ui, draft: &mut CalendarComposerDraft, kind: ComposerPickerKind| {
                if draft.picker.is_some_and(|p| p.kind == kind) {
                    draft.picker = None;
                    return;
                }
                if let Some(fid) = ui.ctx().memory(|m| m.focused()) {
                    ui.ctx().memory_mut(|m| m.surrender_focus(fid));
                }
                let start_day = parse_ymd_or_fallback(&draft.start_date, selected_day);
                let end_day = parse_ymd_or_fallback(&draft.end_date, start_day);
                let (sh, sm) = parse_hm_clamped(&draft.start_hm, 9, 30);
                let (eh, em) = parse_hm_clamped(&draft.end_hm, (sh + 1).min(23), sm);
                let state = match kind {
                    ComposerPickerKind::StartDate => ComposerPickerState {
                        kind,
                        view_month: month_start(start_day),
                        draft_hour: sh,
                        draft_minute: sm,
                        hour_drag_acc: 0.0,
                        minute_drag_acc: 0.0,
                    },
                    ComposerPickerKind::EndDate => ComposerPickerState {
                        kind,
                        view_month: month_start(end_day),
                        draft_hour: eh,
                        draft_minute: em,
                        hour_drag_acc: 0.0,
                        minute_drag_acc: 0.0,
                    },
                    ComposerPickerKind::StartTime => ComposerPickerState {
                        kind,
                        view_month: month_start(start_day),
                        draft_hour: sh,
                        draft_minute: sm,
                        hour_drag_acc: 0.0,
                        minute_drag_acc: 0.0,
                    },
                    ComposerPickerKind::EndTime => ComposerPickerState {
                        kind,
                        view_month: month_start(end_day),
                        draft_hour: eh,
                        draft_minute: em,
                        hour_drag_acc: 0.0,
                        minute_drag_acc: 0.0,
                    },
                };
                draft.picker = Some(state);
                ui.ctx().request_repaint();
            };

        // Helper closure for Date/Time pill with clickable right-side vector icon button.
        // Returns (enter_submitted, picker_btn_clicked).
        let render_icon_input_pill =
            |ui: &mut egui::Ui,
             rect: Rect,
             id_salt: &str,
             buf: &mut String,
             hint: &str,
             is_clock: bool,
             picker_active: bool,
             aria_label: &str|
             -> (bool, bool) {
                let radius = 6.5 * s;
                ui.painter().rect_filled(rect, radius, dom.card_bg);
                let icon_w = 22.0 * s;
                let icon_rect = Rect::from_min_max(
                    Pos2::new((rect.right() - icon_w).max(rect.left()), rect.top() + 1.0 * s),
                    Pos2::new(rect.right() - 1.0 * s, rect.bottom() - 1.0 * s),
                );
                let icon_center = icon_rect.center();
                let edit_h = 15.0 * s;
                let inner = Rect::from_min_max(
                    Pos2::new(rect.left() + 8.0 * s, rect.center().y - edit_h * 0.5),
                    Pos2::new(
                        (icon_rect.left() - 1.0 * s).max(rect.left() + 24.0 * s),
                        rect.center().y + edit_h * 0.5,
                    ),
                );
                let resp = ui
                    .allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                        ui.push_id(id_salt, |ui| {
                            ui.add_sized(
                                inner.size(),
                                egui::TextEdit::singleline(buf)
                                    .frame(false)
                                    .margin(egui::Margin::ZERO)
                                    .hint_text(hint)
                                    .font(tfont(Surface::Panel, TypeRole::Caption, s))
                                    .text_color(theme.primary),
                            )
                        })
                        .inner
                    })
                    .inner;
                let icon_resp = ui
                    .interact(
                        icon_rect,
                        ui.make_persistent_id((id_salt, "picker_btn")),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                icon_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, aria_label)
                });
                if picker_active {
                    ui.painter().rect_filled(
                        icon_rect.shrink(1.0 * s),
                        4.5 * s,
                        linear_premul(opaque_accent, 0.16),
                    );
                } else if icon_resp.hovered() || icon_resp.has_focus() {
                    ui.painter()
                        .rect_filled(icon_rect.shrink(1.0 * s), 4.5 * s, skin.hover_fill);
                }
                let stroke_col = if text_edit_wants_focus(&resp) || picker_active {
                    opaque_accent
                } else {
                    idle_stroke
                };
                ui.painter().rect_stroke(
                    rect,
                    radius,
                    Stroke::new((1.0_f32 * s).max(1.0_f32), stroke_col),
                    StrokeKind::Inside,
                );
                let submitted =
                    (resp.has_focus() || resp.lost_focus()) && enter_pressed && can_save_title;

                let icon_col = if picker_active || icon_resp.hovered() {
                    opaque_accent
                } else {
                    theme.secondary
                };
                if is_clock {
                    paint_mini_clock_icon(ui.painter(), icon_center, 10.0 * s, icon_col);
                } else {
                    paint_mini_calendar_icon(ui.painter(), icon_center, 10.0 * s, icon_col);
                }
                (submitted, icon_resp.clicked())
            };

        // ==================== Row 1: 名称 ====================
        let (row1, _) = ui.allocate_exact_size(Vec2::new(w, 22.0 * s), Sense::hover());
        paint_row_label(ui, row1, "名称");
        let title_box = Rect::from_min_max(
            Pos2::new(row1.left() + label_w + label_gap, row1.top()),
            row1.max,
        );
        ui.painter().rect_filled(title_box, 7.0 * s, dom.card_bg);
        let title_edit_h = 15.5 * s;
        let title_inner = Rect::from_min_max(
            Pos2::new(
                title_box.left() + 8.5 * s,
                title_box.center().y - title_edit_h * 0.5,
            ),
            Pos2::new(
                title_box.right() - 8.5 * s,
                title_box.center().y + title_edit_h * 0.5,
            ),
        );
        let title_resp = ui
            .allocate_new_ui(egui::UiBuilder::new().max_rect(title_inner), |ui| {
                ui.push_id("cal_comp_title", |ui| {
                    ui.add_sized(
                        title_inner.size(),
                        egui::TextEdit::singleline(&mut draft.title)
                            .frame(false)
                            .margin(egui::Margin::ZERO)
                            .hint_text("输入日程名称…")
                            .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                            .text_color(theme.primary),
                    )
                })
                .inner
            })
            .inner;
        if draft.focus_title_once {
            title_resp.request_focus();
            draft.focus_title_once = false;
        }
        let title_stroke = if text_edit_wants_focus(&title_resp) {
            opaque_accent
        } else {
            idle_stroke
        };
        ui.painter().rect_stroke(
            title_box,
            7.0 * s,
            Stroke::new((1.0_f32 * s).max(1.0_f32), title_stroke),
            StrokeKind::Inside,
        );
        if (title_resp.has_focus() || title_resp.lost_focus()) && enter_pressed && can_save_title {
            do_save = true;
        }

        ui.add_space(4.5 * s);

        // Shared horizontal geometry for Row 2 & Row 3 Date/Time columns
        let fields_left = row1.left() + label_w + label_gap;
        let fields_w = (w - label_w - label_gap).max(160.0 * s);
        let col_gap = 6.0 * s;
        let date_w = (fields_w - col_gap) * 0.56;
        let time_w = (fields_w - col_gap - date_w).max(60.0 * s);

        // ==================== Row 2: 开始 ====================
        let (row2, _) = ui.allocate_exact_size(Vec2::new(w, 21.0 * s), Sense::hover());
        paint_row_label(ui, row2, "开始");
        let start_date_rect = Rect::from_min_size(
            Pos2::new(fields_left, row2.top()),
            Vec2::new(date_w, row2.height()),
        );
        let (sub_sd, clk_sd) = render_icon_input_pill(
            ui,
            start_date_rect,
            "cal_start_date",
            &mut draft.start_date,
            "YYYY-MM-DD",
            false,
            draft
                .picker
                .is_some_and(|p| p.kind == ComposerPickerKind::StartDate),
            "选择开始日期",
        );
        do_save |= sub_sd;
        if clk_sd {
            open_picker(ui, &mut draft, ComposerPickerKind::StartDate);
        }
        let start_time_rect = Rect::from_min_size(
            Pos2::new(start_date_rect.right() + col_gap, row2.top()),
            Vec2::new(time_w, row2.height()),
        );
        let (sub_st, clk_st) = render_icon_input_pill(
            ui,
            start_time_rect,
            "cal_start_hm",
            &mut draft.start_hm,
            "20:00",
            true,
            draft
                .picker
                .is_some_and(|p| p.kind == ComposerPickerKind::StartTime),
            "选择开始时间",
        );
        do_save |= sub_st;
        if clk_st {
            open_picker(ui, &mut draft, ComposerPickerKind::StartTime);
        }

        ui.add_space(4.5 * s);

        // ==================== Row 3: 结束 ====================
        let (row3, _) = ui.allocate_exact_size(Vec2::new(w, 21.0 * s), Sense::hover());
        paint_row_label(ui, row3, "结束");
        let end_date_rect = Rect::from_min_size(
            Pos2::new(fields_left, row3.top()),
            Vec2::new(date_w, row3.height()),
        );
        let (sub_ed, clk_ed) = render_icon_input_pill(
            ui,
            end_date_rect,
            "cal_end_date",
            &mut draft.end_date,
            "YYYY-MM-DD",
            false,
            draft
                .picker
                .is_some_and(|p| p.kind == ComposerPickerKind::EndDate),
            "选择结束日期",
        );
        do_save |= sub_ed;
        if clk_ed {
            open_picker(ui, &mut draft, ComposerPickerKind::EndDate);
        }
        let end_time_rect = Rect::from_min_size(
            Pos2::new(end_date_rect.right() + col_gap, row3.top()),
            Vec2::new(time_w, row3.height()),
        );
        let (sub_et, clk_et) = render_icon_input_pill(
            ui,
            end_time_rect,
            "cal_end_hm",
            &mut draft.end_hm,
            "21:00",
            true,
            draft
                .picker
                .is_some_and(|p| p.kind == ComposerPickerKind::EndTime),
            "选择结束时间",
        );
        do_save |= sub_et;
        if clk_et {
            open_picker(ui, &mut draft, ComposerPickerKind::EndTime);
        }

        ui.add_space(4.5 * s);

        // ==================== Row 4: 提醒 (5 枚预设胶囊同行) ====================
        let (row4, _) = ui.allocate_exact_size(Vec2::new(w, 21.0 * s), Sense::hover());
        paint_row_label(ui, row4, "提醒");
        let chip_gap = 4.0 * s;
        let chip_h = 19.5 * s;
        let chip_top = row4.center().y - chip_h * 0.5;
        let chip_galleys: Vec<_> = REMIND_CHIPS
            .iter()
            .map(|&(lbl, val)| {
                let selected = draft.remind_mins == val;
                let weight = if selected {
                    Weight::Medium
                } else {
                    Weight::Regular
                };
                let fg = if selected {
                    dom.accent_pill_fg
                } else {
                    theme.secondary
                };
                ui.painter().layout_no_wrap(
                    lbl.to_owned(),
                    tfont_w(Surface::Panel, TypeRole::Caption, weight, s),
                    fg,
                )
            })
            .collect();
        let total_chip_text_w: f32 = chip_galleys.iter().map(|g| g.size().x).sum();
        let chips_avail_w = (row4.right() - fields_left).max(120.0 * s);
        let chip_pad_x = ((chips_avail_w - total_chip_text_w - chip_gap * 4.0) / 10.0)
            .clamp(3.0 * s, 8.0 * s);
        let mut chip_x = fields_left;
        for (idx, (&(lbl, val), galley)) in REMIND_CHIPS.iter().zip(chip_galleys).enumerate() {
            let selected = draft.remind_mins == val;
            let chip_w = galley.size().x + chip_pad_x * 2.0;
            let chip_rect = Rect::from_min_size(Pos2::new(chip_x, chip_top), Vec2::new(chip_w, chip_h));
            let resp = ui
                .interact(chip_rect, ui.id().with(("cal_comp_rem_chip", idx)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, lbl)
            });
            let bg = if selected {
                if resp.hovered() {
                    dom.accent_pill_hover
                } else {
                    dom.accent_pill_bg
                }
            } else if resp.hovered() {
                dom.chip_hover
            } else {
                dom.chip_bg
            };
            let fg = if selected {
                dom.accent_pill_fg
            } else {
                theme.secondary
            };
            ui.painter().rect_filled(
                chip_rect,
                chip_h * 0.5,
                Color32::from_rgb(bg.r(), bg.g(), bg.b()),
            );
            paint_crisp_galley(
                ui.painter(),
                chip_rect.center() - galley.mesh_bounds.center().to_vec2(),
                galley,
                fg,
            );
            if resp.clicked() {
                draft.remind_mins = val;
            }
            chip_x = chip_rect.right() + chip_gap;
        }

        // Subtle divider before action footer
        ui.add_space(3.5 * s);
        let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0 * s), Sense::hover());
        ui.painter().hline(
            sep_rect.x_range(),
            sep_rect.center().y,
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(theme.line.r(), theme.line.g(), theme.line.b(), 95),
            ),
        );
        ui.add_space(4.0 * s);

        // ==================== Row 5: Hint & Action Footer ====================
        split_row(
            ui,
            22.0 * s,
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0 * s;
                if draft.uid.is_some() {
                    let del_lbl = if draft.confirm_delete {
                        "确认删除"
                    } else {
                        "删除"
                    };
                    let del_bg = if draft.confirm_delete {
                        Color32::from_rgb(120, 28, 36)
                    } else {
                        dom.chip_bg
                    };
                    let del_hover = if draft.confirm_delete {
                        Color32::from_rgb(148, 36, 46)
                    } else {
                        dom.chip_hover
                    };
                    let del_fg = if draft.confirm_delete {
                        Color32::WHITE
                    } else {
                        skin.coral
                    };
                    if island_pill_btn_role(
                        ui,
                        "cal_comp_del",
                        del_lbl,
                        TypeRole::Caption,
                        Weight::Medium,
                        20.5 * s,
                        8.0 * s,
                        del_bg,
                        del_hover,
                        del_fg,
                        s,
                    )
                    .clicked()
                    {
                        if draft.confirm_delete {
                            do_delete = true;
                        } else {
                            draft.confirm_delete = true;
                        }
                    }
                }
            },
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0 * s;
                let can_save = !draft.title.trim().is_empty();
                let save_bg = if can_save {
                    dom.accent_pill_bg
                } else {
                    dom.chip_bg
                };
                let save_hov = if can_save {
                    dom.accent_pill_hover
                } else {
                    dom.chip_bg
                };
                let save_fg = if can_save {
                    dom.accent_pill_fg
                } else {
                    skin.text_muted
                };
                if island_pill_btn_role(
                    ui,
                    "cal_comp_save",
                    "保存到本机",
                    TypeRole::Caption,
                    Weight::Medium,
                    21.0 * s,
                    10.5 * s,
                    save_bg,
                    save_hov,
                    save_fg,
                    s,
                )
                .clicked()
                    && can_save
                {
                    do_save = true;
                }
                if island_pill_btn_role(
                    ui,
                    "cal_comp_cancel",
                    "取消",
                    TypeRole::Caption,
                    Weight::Regular,
                    21.0 * s,
                    9.5 * s,
                    dom.chip_bg,
                    dom.chip_hover,
                    theme.secondary,
                    s,
                )
                .clicked()
                {
                    do_cancel = true;
                }
            },
        );

        if do_delete {
            if let Some(uid) = draft.uid.take() {
                out.commands
                    .push(StageCommand::RemoveLocalCalendarEvent(uid));
            }
            self.calendar_composer_open = false;
            ui.ctx()
                .data_mut(|d| d.remove::<CalendarComposerDraft>(draft_id));
            return;
        }
        if do_cancel {
            self.calendar_composer_open = false;
            ui.ctx()
                .data_mut(|d| d.remove::<CalendarComposerDraft>(draft_id));
            return;
        }
        if do_save {
            let clean_title = draft.title.trim().to_string();
            if !clean_title.is_empty() {
                let start_day = parse_ymd_or_fallback(&draft.start_date, selected_day);
                let end_day = parse_ymd_or_fallback(&draft.end_date, start_day).max(start_day);
                let (sh, sm) = parse_hm_clamped(&draft.start_hm, 9, 30);
                let (eh, em) = parse_hm_clamped(&draft.end_hm, (sh + 1).min(23), sm);
                let start_unix = local_day_hms_ts(start_day, sh, sm);
                let raw_en = local_day_hms_ts(end_day, eh, em);
                let end_unix = Some(if raw_en > start_unix {
                    raw_en
                } else {
                    start_unix + 3600
                });
                out.commands.push(StageCommand::UpsertLocalCalendarEvent {
                    uid: draft.uid.take(),
                    title: clean_title,
                    start_unix,
                    end_unix,
                    all_day: false,
                    location: draft.location.trim().to_string(),
                    reminder_mins: draft.remind_mins,
                });
                self.calendar_selected_day = Some(start_day);
                self.calendar_view_month = Some(month_start(start_day));
                self.calendar_composer_open = false;
                ui.ctx()
                    .data_mut(|d| d.remove::<CalendarComposerDraft>(draft_id));
                return;
            }
        }

        ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
    }

    #[allow(clippy::too_many_arguments)]
    fn render_calendar_agenda(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        body: &PawPanelBodyData<'_>,
        all_events: &[CalendarEvent],
        selected: NaiveDate,
        month: NaiveDate,
        theme: CalendarPageTheme,
        s: f32,
        draft_id: Id,
        out: &mut PawFrameOutput,
    ) {
        let today = body.now.date_naive();
        let now = body.now.timestamp();
        let day_events = events_on_day(all_events, selected);
        let ended_today = selected == today && day_events.iter().any(|ev| event_has_ended(ev, now));
        let visible: Vec<_> = day_events
            .into_iter()
            .filter(|ev| selected != today || self.calendar_show_ended || !event_has_ended(ev, now))
            .collect();
        let problem = body.calendar.filter(|c| {
            matches!(
                c.status,
                CalendarConnectionStatus::AuthRequired | CalendarConnectionStatus::Error
            )
        });
        let has_feed = !body.settings.calendar_ics_url.trim().is_empty()
            || !body.settings.calendar_local_ics_path.trim().is_empty();

        // 顶部单行紧凑栏（20.0 * s）：左侧日期标题，右侧按实际测宽自右向左排布操作按钮
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 20.0 * s));
        let action_role = TypeRole::Caption;
        let action_font = tfont(Surface::Panel, action_role, s);
        let measure_btn_w = |ui: &egui::Ui, label: &str| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), action_font.clone(), theme.secondary)
                .size()
                .x
                + 7.0 * s
        };
        let mut right_cursor = header.right();
        let btn_top = header.top() + 1.5 * s;
        let btn_bottom = header.bottom() - 1.5 * s;

        if selected != today || month != month_start(today) {
            let label = "↶ 回今天";
            let w = measure_btn_w(ui, label);
            let item = Rect::from_min_max(
                Pos2::new(right_cursor - w, btn_top),
                Pos2::new(right_cursor, btn_bottom),
            );
            if calendar_action(ui, item, label, action_role, theme, s).clicked() {
                self.calendar_selected_day = Some(today);
                self.calendar_view_month = Some(month_start(today));
                self.calendar_show_ended = false;
            }
            right_cursor = item.left() - 3.0 * s;
        }
        if ended_today {
            let label = if self.calendar_show_ended {
                "隐藏已结束"
            } else {
                "显示已结束"
            };
            let w = measure_btn_w(ui, label);
            let item = Rect::from_min_max(
                Pos2::new(right_cursor - w, btn_top),
                Pos2::new(right_cursor, btn_bottom),
            );
            if calendar_action(ui, item, label, action_role, theme, s).clicked() {
                self.calendar_show_ended = !self.calendar_show_ended;
            }
            right_cursor = item.left() - 3.0 * s;
        }
        if body.settings.calendar_enabled && has_feed {
            let label = "刷新";
            let w = measure_btn_w(ui, label);
            let item = Rect::from_min_max(
                Pos2::new(right_cursor - w, btn_top),
                Pos2::new(right_cursor, btn_bottom),
            );
            if calendar_action(ui, item, label, action_role, theme, s).clicked() {
                out.commands.push(StageCommand::RefreshCalendar);
            }
            right_cursor = item.left() - 3.0 * s;
        }

        let heading = if selected == today {
            format!("今天 · {}月{}日", selected.month(), selected.day())
        } else {
            let weekday = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]
                [selected.weekday().num_days_from_monday() as usize];
            format!("{}月{}日 {}", selected.month(), selected.day(), weekday)
        };
        let heading_right = (right_cursor - 2.0 * s).max(header.left() + 40.0 * s);
        let heading_rect =
            Rect::from_min_max(header.min, Pos2::new(heading_right, header.bottom()));
        calendar_label(
            ui,
            heading_rect,
            &heading,
            TypeRole::Callout,
            Weight::Medium,
            theme.primary,
            false,
        );

        let mut content = Rect::from_min_max(
            Pos2::new(rect.left(), header.bottom() + 3.0 * s),
            rect.max,
        );
        if let Some(cal) = problem {
            let msg = if cal.status_message.trim().is_empty() {
                cal.status.label()
            } else {
                &cal.status_message
            };
            let error = Rect::from_min_max(
                content.min,
                Pos2::new(content.right(), content.top() + 14.0 * s),
            );
            calendar_label(
                ui,
                error,
                msg,
                TypeRole::Caption,
                Weight::Regular,
                theme.secondary,
                false,
            );
            let hit = ui.interact(error, ui.id().with("calendar_sync_error"), Sense::hover());
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, msg));
            content.min.y = error.bottom() + 2.0 * s;
        }

        if visible.is_empty() {
            let status = match body.calendar.map(|c| c.status) {
                Some(CalendarConnectionStatus::Syncing) => "正在同步日程…",
                _ if problem.is_some() && !ended_today => "暂时无法获取日程",
                _ if ended_today => "当天日程已全部结束",
                _ => "当天暂无日程",
            };
            let height = (content.height() - 22.0 * s).clamp(18.0 * s, 40.0 * s);
            let center = content.center();
            let art = Rect::from_center_size(
                center - Vec2::new(0.0, 8.0 * s),
                Vec2::new(height * 1.10, height),
            );
            ui.painter().image(
                empty_calendar_art(ui.ctx()).id(),
                art,
                Rect::from_min_max(Pos2::new(0.10, 0.13), Pos2::new(0.89, 0.90)),
                Color32::WHITE,
            );
            let message = Rect::from_min_size(
                Pos2::new(content.left(), art.bottom() + 4.0 * s),
                Vec2::new(content.width(), 18.0 * s),
            );
            calendar_label(
                ui,
                message,
                status,
                TypeRole::Body,
                Weight::Medium,
                theme.primary,
                true,
            );
            return;
        }

        let mut list = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("calendar_timeline", selected))
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        list.set_clip_rect(ui.clip_rect().intersect(content));
        {
            let scroll = &mut list.style_mut().spacing.scroll;
            scroll.floating = true;
            scroll.bar_width = 3.5 * s;
            scroll.floating_width = 2.0 * s;
            scroll.floating_allocated_width = 0.0;
            scroll.bar_inner_margin = 1.0 * s;
            scroll.dormant_handle_opacity = 0.35;
            scroll.active_handle_opacity = 0.65;
            scroll.dormant_background_opacity = 0.0;
            scroll.active_background_opacity = 0.0;
        }
        let mut editing = None;
        let scroll_out = egui::ScrollArea::vertical()
            .max_height(content.height())
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (index, ev) in visible.iter().enumerate() {
                    let local = ev.source == CalendarSource::LocalJson;
                    let height = if ev.location.trim().is_empty() {
                        27.0
                    } else {
                        36.0
                    } * s;
                    let (row, hit) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), height),
                        if local {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    let hit = if local {
                        hit.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &ev.title)
                        });
                        hit.on_hover_cursor(CursorIcon::PointingHand)
                    } else {
                        hit
                    };
                    let focused = hit.hovered() || hit.has_focus();
                    if local && focused {
                        ui.painter().rect_filled(row, 5.0 * s, theme.hover);
                    }
                    let dot = row.min + Vec2::new(4.0 * s, 6.5 * s);
                    if index + 1 < visible.len() {
                        ui.painter().vline(
                            dot.x,
                            egui::Rangef::new(dot.y + 3.0 * s, row.bottom() + 3.5 * s),
                            Stroke::new(1.0_f32, theme.line),
                        );
                    }
                    ui.painter()
                        .circle_filled(dot, 1.8 * s, theme.event_dot(ev.source));
                    let ink = if event_has_ended(ev, now) {
                        theme.secondary
                    } else {
                        theme.primary
                    };
                    let left = row.left() + 13.0 * s;
                    let right = row.right() - if local && focused { 26.0 * s } else { 2.0 * s };
                    let line = |offset: f32, h: f32| {
                        Rect::from_min_max(
                            Pos2::new(left, row.top() + offset * s),
                            Pos2::new(right, row.top() + (offset + h) * s),
                        )
                    };
                    calendar_label(
                        ui,
                        line(1.0, 11.0),
                        &calendar_time_span(ev),
                        TypeRole::Caption,
                        Weight::Medium,
                        theme.secondary,
                        false,
                    );
                    calendar_label(
                        ui,
                        line(12.5, 13.5),
                        &ev.title,
                        TypeRole::Callout,
                        Weight::Medium,
                        ink,
                        false,
                    );
                    if !ev.location.trim().is_empty() {
                        calendar_label(
                            ui,
                            line(26.0, 10.0),
                            ev.location.trim(),
                            TypeRole::Caption,
                            Weight::Regular,
                            theme.secondary,
                            false,
                        );
                    }
                    if local && focused {
                        let edit = Rect::from_min_max(
                            Pos2::new(right, row.top() + 8.0 * s),
                            Pos2::new(row.right(), row.top() + 23.0 * s),
                        );
                        calendar_label(
                            ui,
                            edit,
                            "编辑",
                            TypeRole::Caption,
                            Weight::Medium,
                            theme.accent,
                            true,
                        );
                    }
                    if hit.clicked() {
                        editing = Some(*ev);
                    }
                }
            });
        if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
            && list.rect_contains_pointer(scroll_out.inner_rect)
        {
            super::mark_panel_wheel_owned(ui.ctx());
        }
        if let Some(ev) = editing {
            let draft = CalendarComposerDraft::for_event(ev, selected);
            ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
            self.calendar_composer_open = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_composer_date_picker(
    ui: &mut egui::Ui,
    draft: &mut CalendarComposerDraft,
    picker: &mut ComposerPickerState,
    today: NaiveDate,
    selected_day: NaiveDate,
    skin: &DesktopSkinPalette,
    theme: CalendarPageTheme,
    dom: &PageDomainColors,
    opaque_accent: Color32,
    idle_stroke: Color32,
    s: f32,
) -> bool {
    let is_start = picker.kind == ComposerPickerKind::StartDate;
    let current_date = if is_start {
        parse_ymd_or_fallback(&draft.start_date, selected_day)
    } else {
        let start_fb = parse_ymd_or_fallback(&draft.start_date, selected_day);
        parse_ymd_or_fallback(&draft.end_date, start_fb)
    };
    let apply_picked_day = |draft: &mut CalendarComposerDraft, day: NaiveDate| {
        let ymd = day.format("%Y-%m-%d").to_string();
        if is_start {
            draft.start_date = ymd.clone();
            let cur_end = parse_ymd_or_fallback(&draft.end_date, day);
            if day > cur_end {
                draft.end_date = ymd;
            }
        } else {
            draft.end_date = ymd.clone();
            let cur_start = parse_ymd_or_fallback(&draft.start_date, day);
            if day < cur_start {
                draft.start_date = ymd;
            }
        }
    };

    let w = ui.available_width();

    // Header row (17.0 * s): left title | right month switcher + "今天" chip
    let (hdr_rect, _) = ui.allocate_exact_size(Vec2::new(w, 17.0 * s), Sense::hover());
    let title_lbl = if is_start { "开始日期" } else { "结束日期" };

    let today_w = ui
        .painter()
        .layout_no_wrap(
            "今天".to_owned(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
            theme.primary,
        )
        .size()
        .x
        + 11.0 * s;
    let today_rect = Rect::from_min_max(
        Pos2::new(hdr_rect.right() - today_w, hdr_rect.top() + 0.5 * s),
        Pos2::new(hdr_rect.right(), hdr_rect.bottom() - 0.5 * s),
    );
    let today_resp = ui
        .interact(
            today_rect,
            ui.make_persistent_id("cal_picker_today_btn"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    today_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "今天")
    });
    let today_bg = if today_resp.hovered() || today_resp.has_focus() {
        dom.chip_hover
    } else {
        dom.chip_bg
    };
    let today_bg_solid = Color32::from_rgb(today_bg.r(), today_bg.g(), today_bg.b());
    ui.painter()
        .rect_filled(today_rect, today_rect.height() * 0.5, today_bg_solid);
    let today_ink = ensure_contrast_over(opaque_accent, today_bg_solid, 4.5);
    calendar_label(
        ui,
        today_rect,
        "今天",
        TypeRole::Caption,
        Weight::Medium,
        today_ink,
        true,
    );
    if today_resp.clicked() {
        picker.view_month = month_start(today);
        apply_picked_day(draft, today);
        return false;
    }

    let nav_w = 16.0 * s;
    let next_rect = Rect::from_min_max(
        Pos2::new(today_rect.left() - 5.0 * s - nav_w, hdr_rect.top() + 0.5 * s),
        Pos2::new(today_rect.left() - 5.0 * s, hdr_rect.bottom() - 0.5 * s),
    );
    let month_text = format!("{}年{}月", picker.view_month.year(), picker.view_month.month());
    let month_w = ui
        .painter()
        .layout_no_wrap(
            month_text.clone(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
            theme.primary,
        )
        .size()
        .x
        + 8.0 * s;
    let month_rect = Rect::from_min_max(
        Pos2::new(next_rect.left() - month_w, hdr_rect.top()),
        Pos2::new(next_rect.left(), hdr_rect.bottom()),
    );
    let prev_rect = Rect::from_min_max(
        Pos2::new(month_rect.left() - nav_w, hdr_rect.top() + 0.5 * s),
        Pos2::new(month_rect.left(), hdr_rect.bottom() - 0.5 * s),
    );
    if calendar_action(ui, prev_rect, "‹", TypeRole::Caption, theme, s).clicked() {
        picker.view_month = shift_month(picker.view_month, -1);
    }
    calendar_label(
        ui,
        month_rect,
        &month_text,
        TypeRole::Caption,
        Weight::Medium,
        theme.primary,
        true,
    );
    if calendar_action(ui, next_rect, "›", TypeRole::Caption, theme, s).clicked() {
        picker.view_month = shift_month(picker.view_month, 1);
    }

    let title_rect = Rect::from_min_max(
        hdr_rect.min,
        Pos2::new(
            (prev_rect.left() - 4.0 * s).max(hdr_rect.left() + 44.0 * s),
            hdr_rect.bottom(),
        ),
    );
    calendar_label(
        ui,
        title_rect,
        title_lbl,
        TypeRole::Callout,
        Weight::Medium,
        theme.primary,
        false,
    );

    ui.add_space(2.0 * s);

    // Compact 7x6 month grid card (93.0 * s)
    let (grid_card, _) = ui.allocate_exact_size(Vec2::new(w, 93.0 * s), Sense::hover());
    ui.painter().rect_filled(grid_card, 8.0 * s, dom.card_bg);
    ui.painter().rect_stroke(
        grid_card,
        8.0 * s,
        Stroke::new((1.0_f32 * s).max(1.0_f32), idle_stroke),
        StrokeKind::Inside,
    );

    if ui.rect_contains_pointer(grid_card) {
        super::mark_panel_wheel_owned(ui.ctx());
        let ctx = ui.ctx();
        let pass_nr = ctx.cumulative_pass_nr();
        let (scroll, now_t) = ctx.input(|i| (i.raw_scroll_delta.y, i.time));
        if scroll.abs() > 0.1 {
            let wheel_id = Id::new("peeko_cal_picker_month_wheel");
            let (mut accum, mut last_at, mut last_step_at, mut last_step_pass) = ctx
                .data(|d| d.get_temp::<(f32, f64, f64, u64)>(wheel_id))
                .unwrap_or((0.0, 0.0, -1.0, u64::MAX));
            if (now_t > 0.0 && (now_t - last_at).abs() > 0.18) || accum * scroll < 0.0 {
                accum = 0.0;
            }
            last_at = now_t;
            accum += scroll;
            let step_ready = pass_nr != last_step_pass
                && (now_t <= 0.0
                    || last_step_at < 0.0
                    || (now_t - last_step_at).abs() >= 0.10);
            if accum.abs() >= 8.0 && step_ready {
                let delta_month = if accum < 0.0 { 1 } else { -1 };
                accum = 0.0;
                last_step_at = now_t;
                last_step_pass = pass_nr;
                picker.view_month = shift_month(picker.view_month, delta_month);
                ctx.input_mut(|i| {
                    i.raw_scroll_delta = Vec2::ZERO;
                    i.smooth_scroll_delta = Vec2::ZERO;
                });
            }
            ctx.data_mut(|d| {
                d.insert_temp(wheel_id, (accum, last_at, last_step_at, last_step_pass));
            });
        }
    }

    let grid_left = grid_card.left() + 4.0 * s;
    let grid_w = (grid_card.width() - 8.0 * s).max(140.0 * s);
    let cell_w = grid_w / 7.0;
    let wd_top = grid_card.top() + 1.5 * s;
    let wd_h = 11.5 * s;
    for (col, label) in ["一", "二", "三", "四", "五", "六", "日"]
        .iter()
        .enumerate()
    {
        calendar_label(
            ui,
            Rect::from_min_size(
                Pos2::new(grid_left + col as f32 * cell_w, wd_top),
                Vec2::new(cell_w, wd_h),
            ),
            label,
            TypeRole::Axis,
            Weight::Regular,
            theme.secondary,
            true,
        );
    }

    let days_top = wd_top + wd_h;
    let row_h = ((grid_card.bottom() - 2.0 * s) - days_top) / 6.0;
    let pill_w = (cell_w - 6.0 * s).clamp(20.0 * s, 30.0 * s);
    let pill_h = (row_h - 1.0 * s).max(11.5 * s);
    let pill_r = 4.2 * s;
    let card_rgb = Color32::from_rgb(dom.card_bg.r(), dom.card_bg.g(), dom.card_bg.b());
    let active_ink = ensure_contrast_over(theme.on_selection, opaque_accent, 4.5);
    let today_ring_ink = ensure_contrast_over(opaque_accent, card_rgb, 4.5);

    for (index, day) in month_grid(picker.view_month).into_iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(
                grid_left + (index % 7) as f32 * cell_w,
                days_top + (index / 7) as f32 * row_h,
            ),
            Vec2::new(cell_w, row_h),
        );
        let hit = ui
            .interact(cell, ui.id().with(("cal_picker_day", day)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let active = day == current_date;
        let is_today = day == today;
        hit.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                true,
                active,
                day.format("%Y年%m月%d日").to_string(),
            )
        });
        let pill = Rect::from_center_size(cell.center(), Vec2::new(pill_w, pill_h));
        if active {
            ui.painter().rect_filled(pill, pill_r, opaque_accent);
        } else if hit.hovered() {
            ui.painter().rect_filled(pill, pill_r, skin.hover_fill);
        }
        if (is_today && !active) || hit.has_focus() {
            let stroke_col = if active { active_ink } else { opaque_accent };
            ui.painter().rect_stroke(
                pill,
                pill_r,
                Stroke::new((1.0_f32 * s).max(1.0_f32), stroke_col),
                StrokeKind::Inside,
            );
        }
        let ink = if active {
            active_ink
        } else if is_today {
            today_ring_ink
        } else if day.month() != picker.view_month.month() {
            theme.adjacent
        } else {
            theme.primary
        };
        calendar_label(
            ui,
            cell,
            &day.day().to_string(),
            TypeRole::Caption,
            if active || is_today {
                Weight::Medium
            } else {
                Weight::Regular
            },
            ink,
            true,
        );
        if hit.clicked() {
            apply_picked_day(draft, day);
            return false;
        }
    }

    ui.add_space(3.0 * s);

    // Footer row (19.0 * s): left selected preview | right "取消"
    let mut canceled = false;
    split_row(
        ui,
        19.0 * s,
        |ui| {
            let preview = format!("已选 {}", current_date.format("%Y-%m-%d"));
            let g = ui.painter().layout_no_wrap(
                preview,
                tfont(Surface::Panel, TypeRole::Caption, s),
                theme.secondary,
            );
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            paint_crisp_galley(
                ui.painter(),
                r.center() - g.mesh_bounds.center().to_vec2(),
                g,
                theme.secondary,
            );
        },
        |ui| {
            if island_pill_btn_role(
                ui,
                "cal_date_picker_cancel",
                "取消",
                TypeRole::Caption,
                Weight::Regular,
                18.5 * s,
                9.5 * s,
                dom.chip_bg,
                dom.chip_hover,
                theme.secondary,
                s,
            )
            .clicked()
            {
                canceled = true;
            }
        },
    );
    !canceled
}

#[allow(clippy::too_many_arguments)]
fn render_composer_time_wheel_picker(
    ui: &mut egui::Ui,
    draft: &mut CalendarComposerDraft,
    picker: &mut ComposerPickerState,
    selected_day: NaiveDate,
    enter_pressed: bool,
    skin: &DesktopSkinPalette,
    theme: CalendarPageTheme,
    dom: &PageDomainColors,
    opaque_accent: Color32,
    idle_stroke: Color32,
    s: f32,
) -> bool {
    let is_start = picker.kind == ComposerPickerKind::StartTime;
    let w = ui.available_width();

    // Header row (17.0 * s): top-left "开始时间"/"结束时间" | top-right date & live time preview
    let (hdr_rect, _) = ui.allocate_exact_size(Vec2::new(w, 17.0 * s), Sense::hover());
    let title_lbl = if is_start { "开始时间" } else { "结束时间" };
    let active_ymd = if is_start {
        &draft.start_date
    } else {
        &draft.end_date
    };
    let preview_txt = format!(
        "{}  {:02}:{:02}",
        active_ymd, picker.draft_hour, picker.draft_minute
    );
    let preview_w = ui
        .painter()
        .layout_no_wrap(
            preview_txt.clone(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            theme.secondary,
        )
        .size()
        .x
        + 4.0 * s;
    let preview_rect = Rect::from_min_max(
        Pos2::new((hdr_rect.right() - preview_w).max(hdr_rect.left() + 60.0 * s), hdr_rect.top()),
        hdr_rect.max,
    );
    let title_rect = Rect::from_min_max(
        hdr_rect.min,
        Pos2::new(
            (preview_rect.left() - 6.0 * s).max(hdr_rect.left() + 52.0 * s),
            hdr_rect.bottom(),
        ),
    );
    calendar_label(
        ui,
        title_rect,
        title_lbl,
        TypeRole::Callout,
        Weight::Medium,
        theme.primary,
        false,
    );
    calendar_label(
        ui,
        preview_rect,
        &preview_txt,
        TypeRole::Caption,
        Weight::Regular,
        theme.secondary,
        true,
    );

    ui.add_space(2.5 * s);

    // Center sleek rounded wheel card (91.0 * s)
    let (wheel_row, _) = ui.allocate_exact_size(Vec2::new(w, 91.0 * s), Sense::hover());
    let card_w = (w * 0.80).clamp(184.0 * s, 268.0 * s).min(w);
    let wheel_card = Rect::from_center_size(wheel_row.center(), Vec2::new(card_w, wheel_row.height()));

    let panel_rgb = Color32::from_rgb(theme.panel.r(), theme.panel.g(), theme.panel.b());
    let well_rgb = Color32::from_rgb(
        skin.segmented_well.r(),
        skin.segmented_well.g(),
        skin.segmented_well.b(),
    );
    let wheel_well_bg = mix_rgb(panel_rgb, well_rgb, 0.45);
    let wheel_well_fill = if theme.panel.a() < 255 {
        linear_premul(wheel_well_bg, 0.58)
    } else {
        wheel_well_bg
    };
    ui.painter().rect_filled(wheel_card, 9.0 * s, wheel_well_fill);
    ui.painter().rect_stroke(
        wheel_card,
        9.0 * s,
        Stroke::new((1.0_f32 * s).max(1.0_f32), idle_stroke),
        StrokeKind::Inside,
    );

    if ui.rect_contains_pointer(wheel_card) {
        super::mark_panel_wheel_owned(ui.ctx());
    }

    let sep_w = 16.0 * s;
    let col_pad_x = 8.0 * s;
    let hour_left = wheel_card.left() + col_pad_x;
    let hour_right = wheel_card.center().x - sep_w * 0.5;
    let min_left = wheel_card.center().x + sep_w * 0.5;
    let min_right = wheel_card.right() - col_pad_x;

    // Column headers: "小时" & "分钟"
    let col_hdr_top = wheel_card.top() + 2.5 * s;
    let col_hdr_h = 12.5 * s;
    calendar_label(
        ui,
        Rect::from_min_max(
            Pos2::new(hour_left, col_hdr_top),
            Pos2::new(hour_right, col_hdr_top + col_hdr_h),
        ),
        "小时",
        TypeRole::Caption,
        Weight::Regular,
        theme.secondary,
        true,
    );
    calendar_label(
        ui,
        Rect::from_min_max(
            Pos2::new(min_left, col_hdr_top),
            Pos2::new(min_right, col_hdr_top + col_hdr_h),
        ),
        "分钟",
        TypeRole::Caption,
        Weight::Regular,
        theme.secondary,
        true,
    );

    let rows_top = wheel_card.top() + 16.5 * s;
    let rows_bottom = wheel_card.bottom() - 3.5 * s;
    let row_h = (rows_bottom - rows_top) / 5.0;
    let center_y = rows_top + 2.5 * row_h;

    // Unified center highlight band spanning both columns
    let band_rect = Rect::from_center_size(
        Pos2::new(wheel_card.center().x, center_y),
        Vec2::new((wheel_card.width() - 14.0 * s).max(60.0 * s), 17.0 * s),
    );
    ui.painter()
        .rect_filled(band_rect, 5.5 * s, linear_premul(opaque_accent, 0.22));

    let band_eff_bg = mix_rgb(wheel_well_bg, opaque_accent, 0.22);
    let center_ink = ensure_contrast_over(theme.primary, band_eff_bg, 4.5);
    let wheel_secondary = ensure_contrast_over(theme.secondary, wheel_well_bg, 3.5);
    let near_ink = linear_scale_alpha(wheel_secondary, 0.86);
    let far_ink = linear_scale_alpha(wheel_secondary, 0.52);

    // Bold centered ":" separator
    calendar_label(
        ui,
        Rect::from_center_size(
            Pos2::new(wheel_card.center().x, center_y - 0.5 * s),
            Vec2::new(sep_w, 16.0 * s),
        ),
        ":",
        TypeRole::Body,
        Weight::Bold,
        center_ink,
        true,
    );

    let hour_col_rect = Rect::from_min_max(
        Pos2::new(hour_left, rows_top),
        Pos2::new(hour_right, rows_bottom),
    );
    let min_col_rect = Rect::from_min_max(
        Pos2::new(min_left, rows_top),
        Pos2::new(min_right, rows_bottom),
    );

    render_time_wheel_column(
        ui,
        hour_col_rect,
        row_h,
        &mut picker.draft_hour,
        24,
        &mut picker.hour_drag_acc,
        "cal_wheel_hour",
        "小时滚轮",
        center_ink,
        near_ink,
        far_ink,
        skin.hover_fill,
        s,
    );
    render_time_wheel_column(
        ui,
        min_col_rect,
        row_h,
        &mut picker.draft_minute,
        60,
        &mut picker.minute_drag_acc,
        "cal_wheel_minute",
        "分钟滚轮",
        center_ink,
        near_ink,
        far_ink,
        skin.hover_fill,
        s,
    );

    ui.add_space(3.5 * s);

    // Footer row (20.0 * s): left subtle hint | right "取消" & "完成"
    let mut canceled = false;
    let mut confirmed = enter_pressed;
    split_row(
        ui,
        20.0 * s,
        |ui| {
            let g = ui.painter().layout_no_wrap(
                "滚轮或拖动调整".to_owned(),
                tfont(Surface::Panel, TypeRole::Axis, s),
                theme.adjacent,
            );
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            paint_crisp_galley(
                ui.painter(),
                r.center() - g.mesh_bounds.center().to_vec2(),
                g,
                theme.adjacent,
            );
        },
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            if island_pill_btn_role(
                ui,
                "cal_time_picker_done",
                "完成",
                TypeRole::Caption,
                Weight::Medium,
                19.5 * s,
                11.0 * s,
                dom.accent_pill_bg,
                dom.accent_pill_hover,
                dom.accent_pill_fg,
                s,
            )
            .clicked()
            {
                confirmed = true;
            }
            if island_pill_btn_role(
                ui,
                "cal_time_picker_cancel",
                "取消",
                TypeRole::Caption,
                Weight::Regular,
                19.5 * s,
                9.5 * s,
                dom.chip_bg,
                dom.chip_hover,
                theme.secondary,
                s,
            )
            .clicked()
            {
                canceled = true;
            }
        },
    );

    if canceled {
        return false;
    }
    if confirmed {
        let formatted = format!("{:02}:{:02}", picker.draft_hour, picker.draft_minute);
        if is_start {
            draft.start_hm = formatted;
            let start_day = parse_ymd_or_fallback(&draft.start_date, selected_day);
            let end_day = parse_ymd_or_fallback(&draft.end_date, start_day);
            if end_day <= start_day {
                let start_total = picker.draft_hour * 60 + picker.draft_minute;
                let (eh, em) = parse_hm_clamped(
                    &draft.end_hm,
                    (picker.draft_hour + 1).min(23),
                    picker.draft_minute,
                );
                let end_total = eh * 60 + em;
                if end_total <= start_total {
                    let bumped = (start_total + 60).min(23 * 60 + 59);
                    draft.end_hm = format!("{:02}:{:02}", bumped / 60, bumped % 60);
                }
            }
        } else {
            draft.end_hm = formatted;
        }
        return false;
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn render_time_wheel_column(
    ui: &mut egui::Ui,
    col_rect: Rect,
    row_h: f32,
    value: &mut u32,
    modulus: u32,
    drag_acc: &mut f32,
    salt: &str,
    aria_label: &str,
    center_ink: Color32,
    near_ink: Color32,
    far_ink: Color32,
    hover_fill: Color32,
    s: f32,
) {
    let prev_val = *value;
    let mut col_resp = ui.interact(
        col_rect,
        ui.make_persistent_id(salt),
        Sense::click_and_drag(),
    );
    col_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, aria_label)
    });
    col_resp = if col_resp.dragged() {
        col_resp.on_hover_cursor(CursorIcon::Grabbing)
    } else {
        col_resp.on_hover_cursor(CursorIcon::Grab)
    };

    if ui.rect_contains_pointer(col_rect) {
        super::mark_panel_wheel_owned(ui.ctx());
        let ctx = ui.ctx();
        let pass_nr = ctx.cumulative_pass_nr();
        let (scroll, now_t) = ctx.input(|i| (i.raw_scroll_delta.y, i.time));
        if scroll.abs() > 0.1 {
            let wheel_id = Id::new(("peeko_cal_time_wheel", salt));
            let (mut accum, mut last_at, mut last_step_pass) = ctx
                .data(|d| d.get_temp::<(f32, f64, u64)>(wheel_id))
                .unwrap_or((0.0, 0.0, u64::MAX));
            if (now_t > 0.0 && (now_t - last_at).abs() > 0.25) || accum * scroll < 0.0 {
                accum = 0.0;
            }
            last_at = now_t;
            accum += scroll;
            if accum.abs() >= 12.0 && pass_nr != last_step_pass {
                if accum < 0.0 {
                    *value = (*value + 1) % modulus;
                } else {
                    *value = (*value + modulus - 1) % modulus;
                }
                accum = 0.0;
                last_step_pass = pass_nr;
                ctx.input_mut(|i| {
                    i.raw_scroll_delta = Vec2::ZERO;
                    i.smooth_scroll_delta = Vec2::ZERO;
                });
            }
            ctx.data_mut(|d| {
                d.insert_temp(wheel_id, (accum, last_at, last_step_pass));
            });
        }
    }

    if col_resp.drag_started() {
        *drag_acc = 0.0;
    }
    if col_resp.dragged() {
        *drag_acc += col_resp.drag_delta().y;
        let step_px = (16.0 * s).max(10.0);
        while drag_acc.abs() >= step_px {
            if *drag_acc < 0.0 {
                *value = (*value + 1) % modulus;
                *drag_acc += step_px;
            } else {
                *value = (*value + modulus - 1) % modulus;
                *drag_acc -= step_px;
            }
        }
    }
    if col_resp.drag_stopped() {
        *drag_acc = 0.0;
    }

    if col_resp.clicked() {
        if let Some(pos) = col_resp
            .interact_pointer_pos()
            .or_else(|| col_resp.hover_pos())
        {
            let row_idx = ((pos.y - col_rect.top()) / row_h).floor() as i32;
            let offset = (row_idx - 2).clamp(-2, 2);
            if offset != 0 {
                *value = ((*value as i32 + offset).rem_euclid(modulus as i32)) as u32;
            }
        }
    }
    if *value != prev_val {
        ui.ctx().request_repaint();
    }

    let hover_pos = if !col_resp.dragged() {
        col_resp.hover_pos()
    } else {
        None
    };
    for offset in -2_i32..=2_i32 {
        let row_idx = (offset + 2) as usize;
        let row_rect = Rect::from_min_size(
            Pos2::new(col_rect.left(), col_rect.top() + row_idx as f32 * row_h),
            Vec2::new(col_rect.width(), row_h),
        );
        let item_val = ((*value as i32 + offset).rem_euclid(modulus as i32)) as u32;
        if offset != 0 && hover_pos.is_some_and(|p| row_rect.contains(p)) {
            let hover_pill = Rect::from_center_size(
                row_rect.center(),
                Vec2::new(
                    (col_rect.width() - 8.0 * s).max(28.0 * s),
                    (row_h - 1.0 * s).max(11.0 * s),
                ),
            );
            ui.painter().rect_filled(hover_pill, 4.0 * s, hover_fill);
        }
        let (role, weight, ink) = match offset.abs() {
            0 => (TypeRole::Body, Weight::Bold, center_ink),
            1 => (TypeRole::Caption, Weight::Regular, near_ink),
            _ => (TypeRole::Axis, Weight::Regular, far_ink),
        };
        calendar_label(
            ui,
            row_rect,
            &format!("{item_val:02}"),
            role,
            weight,
            ink,
            true,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_calendar_month(
    ui: &mut egui::Ui,
    rect: Rect,
    month: &mut NaiveDate,
    selected: &mut NaiveDate,
    today: NaiveDate,
    events: &[CalendarEvent],
    theme: CalendarPageTheme,
    s: f32,
) -> bool {
    if ui.rect_contains_pointer(rect) {
        super::mark_panel_wheel_owned(ui.ctx());
        let ctx = ui.ctx();
        let pass_nr = ctx.cumulative_pass_nr();
        let (scroll, now_t) = ctx.input(|i| (i.raw_scroll_delta.y, i.time));
        if scroll.abs() > 0.1 {
            let wheel_id = Id::new("peeko_cal_month_wheel");
            let (mut accum, mut last_at, mut last_step_at, mut last_step_pass) = ctx
                .data(|d| d.get_temp::<(f32, f64, f64, u64)>(wheel_id))
                .unwrap_or((0.0, 0.0, -1.0, u64::MAX));
            if (now_t > 0.0 && (now_t - last_at).abs() > 0.18) || accum * scroll < 0.0 {
                accum = 0.0;
            }
            last_at = now_t;
            accum += scroll;
            let step_ready = pass_nr != last_step_pass
                && (now_t <= 0.0
                    || last_step_at < 0.0
                    || (now_t - last_step_at).abs() >= 0.10);
            if accum.abs() >= 8.0 && step_ready {
                let delta_month = if accum < 0.0 { 1 } else { -1 };
                accum = 0.0;
                last_step_at = now_t;
                last_step_pass = pass_nr;
                *month = shift_month(*month, delta_month);
                ctx.input_mut(|i| {
                    i.raw_scroll_delta = Vec2::ZERO;
                    i.smooth_scroll_delta = Vec2::ZERO;
                });
            }
            ctx.data_mut(|d| {
                d.insert_temp(wheel_id, (accum, last_at, last_step_at, last_step_pass));
            });
        }
    }
    let controls_y = rect.top() + 1.5 * s;
    for (offset, label, delta) in [(31.0_f32, "‹", -1), (15.5, "›", 1)] {
        let nav = Rect::from_min_size(
            Pos2::new(rect.right() - offset * s, controls_y),
            Vec2::new(15.5 * s, 15.5 * s),
        );
        let hit = calendar_action(ui, nav, label, TypeRole::Caption, theme, s);
        if hit.clicked() {
            *month = shift_month(*month, delta);
        }
    }
    let year = format!("{}年", month.year());
    let year_width = ui
        .painter()
        .layout_no_wrap(
            year.clone(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            theme.secondary,
        )
        .size()
        .x;
    let heading_y = rect.top() + 0.5 * s;
    let heading_h = 18.0 * s;
    calendar_label(
        ui,
        Rect::from_min_size(
            Pos2::new(rect.left() + 2.0 * s, heading_y),
            Vec2::new(year_width + 1.0 * s, heading_h),
        ),
        &year,
        TypeRole::Caption,
        Weight::Medium,
        theme.secondary,
        false,
    );
    let x = rect.left() + 2.0 * s + year_width + 3.5 * s;
    calendar_label(
        ui,
        Rect::from_min_max(
            Pos2::new(x, heading_y),
            Pos2::new(rect.right() - 33.0 * s, heading_y + heading_h),
        ),
        &format!("{}月", month.month()),
        TypeRole::Headline,
        Weight::Bold,
        theme.primary,
        false,
    );

    let cell_w = rect.width() / 7.0;
    let grid_top = rect.top() + 35.0 * s;
    for (col, label) in ["一", "二", "三", "四", "五", "六", "日"]
        .iter()
        .enumerate()
    {
        calendar_label(
            ui,
            Rect::from_min_size(
                Pos2::new(rect.left() + col as f32 * cell_w, rect.top() + 19.5 * s),
                Vec2::new(cell_w, 14.5 * s),
            ),
            label,
            TypeRole::Caption,
            Weight::Regular,
            theme.secondary,
            true,
        );
    }
    let row_h = (rect.bottom() - grid_top) / 6.0;
    let shape_side = (cell_w.min(row_h) - 1.5 * s).max(12.0 * s);
    let radius = (shape_side * 0.27).clamp(3.8 * s, 5.0 * s);
    let mut date_clicked = false;
    for (index, day) in month_grid(*month).into_iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(
                rect.left() + (index % 7) as f32 * cell_w,
                grid_top + (index / 7) as f32 * row_h,
            ),
            Vec2::new(cell_w, row_h),
        );
        let hit = ui
            .interact(cell, ui.id().with(("calendar_day", day)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        hit.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                true,
                day == *selected,
                day.format("%Y年%m月%d日").to_string(),
            )
        });
        let active = day == *selected;
        let current = day == today;
        let shape = Rect::from_center_size(cell.center(), Vec2::splat(shape_side));
        if active {
            ui.painter().rect_filled(shape, radius, theme.accent);
        } else if hit.hovered() {
            ui.painter().rect_filled(shape, radius, theme.hover);
        }
        if (current && !active) || hit.has_focus() {
            let stroke = if active {
                theme.on_selection
            } else {
                theme.accent
            };
            ui.painter().rect_stroke(
                shape,
                radius,
                Stroke::new(1.0_f32, stroke),
                StrokeKind::Inside,
            );
        }
        let ink = if active {
            theme.on_selection
        } else if current {
            theme.accent
        } else if day.month() != month.month() {
            theme.adjacent
        } else {
            theme.primary
        };
        let occurrence = events.iter().find(|ev| occurs_on(ev, day));
        let text_rect = if occurrence.is_some() {
            cell.translate(Vec2::new(0.0, -1.1 * s))
        } else {
            cell
        };
        calendar_label(
            ui,
            text_rect,
            &day.day().to_string(),
            TypeRole::Caption,
            if active || current {
                Weight::Medium
            } else {
                Weight::Regular
            },
            ink,
            true,
        );
        if let Some(ev) = occurrence {
            let ink = if active {
                theme.on_selection
            } else {
                theme.event_dot(ev.source)
            };
            ui.painter().circle_filled(
                Pos2::new(shape.center().x, shape.bottom() - 1.9 * s),
                1.1 * s,
                ink,
            );
        }
        if hit.clicked() {
            *selected = day;
            *month = month_start(day);
            date_clicked = true;
        }
    }
    date_clicked
}

#[cfg(test)]
mod calendar_layout_tests {
    use super::*;

    fn find_text_rect_in_shape(shape: &egui::Shape, label: &str) -> Option<Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
            }
            egui::Shape::Vec(items) => items
                .iter()
                .find_map(|item| find_text_rect_in_shape(item, label)),
            _ => None,
        }
    }

    fn find_text_rect(frame: &egui::FullOutput, label: &str) -> Option<Rect> {
        frame
            .shapes
            .iter()
            .find_map(|clipped| find_text_rect_in_shape(&clipped.shape, label))
    }

    fn text_rect(frame: &egui::FullOutput, label: &str) -> Rect {
        find_text_rect(frame, label).unwrap_or_else(|| panic!("missing calendar label {label}"))
    }

    fn find_text_center(frame: &egui::FullOutput, label: &str) -> Option<Pos2> {
        find_text_rect(frame, label).map(|rect| rect.center())
    }

    fn text_center(frame: &egui::FullOutput, label: &str) -> Pos2 {
        find_text_center(frame, label)
            .unwrap_or_else(|| panic!("missing calendar label {label}"))
    }

    #[test]
    fn parse_hm_clamped_accepts_flexible_time_formats() {
        assert_eq!(parse_hm_clamped("18", 9, 30), (18, 0));
        assert_eq!(parse_hm_clamped("19", 10, 30), (19, 0));
        assert_eq!(parse_hm_clamped("9", 10, 30), (9, 0));
        assert_eq!(parse_hm_clamped("930", 10, 30), (9, 30));
        assert_eq!(parse_hm_clamped("1830", 9, 30), (18, 30));
        assert_eq!(parse_hm_clamped("18.30", 9, 30), (18, 30));
        assert_eq!(parse_hm_clamped("18点", 9, 30), (18, 0));
        assert_eq!(parse_hm_clamped("18点30分", 9, 30), (18, 30));
        assert_eq!(parse_hm_clamped("18时05分", 9, 30), (18, 5));
        assert_eq!(parse_hm_clamped("１８：１５", 9, 30), (18, 15));
        assert_eq!(parse_hm_clamped("18:", 9, 30), (18, 0));
        assert_eq!(parse_hm_clamped("25:75", 9, 30), (23, 59));
        assert_eq!(parse_hm_clamped("", 9, 30), (9, 30));
        assert_eq!(parse_hm_clamped("abc", 9, 30), (9, 30));
    }

    #[test]
    fn parse_ymd_or_fallback_supports_flexible_date_formats() {
        let fb = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        assert_eq!(
            parse_ymd_or_fallback("2026-11-26", fb),
            NaiveDate::from_ymd_opt(2026, 11, 26).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("2026/12/03", fb),
            NaiveDate::from_ymd_opt(2026, 12, 3).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("2026.1.5", fb),
            NaiveDate::from_ymd_opt(2026, 1, 5).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("12-08", fb),
            NaiveDate::from_ymd_opt(2026, 12, 8).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("09/15", fb),
            NaiveDate::from_ymd_opt(2026, 9, 15).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("2026年11月30日", fb),
            NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("２０２６－１１－２８", fb),
            NaiveDate::from_ymd_opt(2026, 11, 28).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("20261129", fb),
            NaiveDate::from_ymd_opt(2026, 11, 29).unwrap()
        );
        assert_eq!(parse_ymd_or_fallback("2026-02-30", fb), fb);
        assert_eq!(parse_ymd_or_fallback("", fb), fb);
        assert_eq!(parse_ymd_or_fallback("not-a-date", fb), fb);
    }

    #[test]
    fn remind_chip_mapping_covers_all_five_presets() {
        assert_eq!(
            REMIND_CHIPS,
            [
                ("不提醒", None),
                ("准时", Some(0)),
                ("提前5分", Some(5)),
                ("提前15分", Some(15)),
                ("提前30分", Some(30)),
            ]
        );
        assert_eq!(snap_remind_chip(None), None);
        assert_eq!(snap_remind_chip(Some(0)), Some(0));
        assert_eq!(snap_remind_chip(Some(5)), Some(5));
        assert_eq!(snap_remind_chip(Some(15)), Some(15));
        assert_eq!(snap_remind_chip(Some(30)), Some(30));
        assert_eq!(snap_remind_chip(Some(10)), Some(15));
        assert_eq!(snap_remind_chip(Some(45)), Some(30));
    }

    #[test]
    fn calendar_reference_states_keep_actions_fixed_and_add_to_selected_day() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let today = now.date_naive();
        let next = today.succ_opt().unwrap();
        let event_on = |day: NaiveDate, title: &str, hour, minute| CalendarEvent {
            uid: title.into(),
            title: title.into(),
            start_unix: local_day_hms_ts(day, hour, minute),
            end_unix: Some(local_day_hms_ts(
                day,
                hour + u32::from(minute == 30),
                (minute + 30) % 60,
            )),
            source: CalendarSource::LocalJson,
            location: String::new(),
            all_day: false,
            reminder_mins: None,
            meeting_provider: Default::default(),
        };
        let calendar = CalendarSnapshot {
            events: vec![
                event_on(next, "项目例会", 9, 30),
                event_on(next, "设计评审", 11, 0),
                event_on(next, "核对报价单", 15, 0),
                event_on(next, "周报同步", 17, 0),
            ],
            ..Default::default()
        };
        let ended_calendar = CalendarSnapshot {
            events: vec![
                event_on(today, "晨会复盘", 9, 0),
                event_on(today, "下午评审", 16, 0),
            ],
            ..Default::default()
        };
        for preset in [
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::FluidCloud,
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::MistMica,
        ] {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let skin = DesktopSkinPalette::resolve(preset, 888, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            let settings = Settings {
                desktop_skin: preset,
                calendar_enabled: true,
                ..Default::default()
            };
            let mut panel = PawPanelState::default();
            let mut daily = DailyState::default();
            let weather = WeatherPairSnapshot::default();
            let clip = SafeClipboardService::start(false, || {});
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };
            let mut render_with =
                |panel: &mut PawPanelState, cal: &CalendarSnapshot, events| {
                    let mut result = PawFrameOutput::default();
                    let frame = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(365.0, 186.0),
                            )),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: Some(cal),
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                panel.render_tab_calendar(ui, &body, &mut false, &mut result);
                            });
                        },
                    );
                    (frame, result)
                };
            let (empty, _) = render_with(&mut panel, &calendar, vec![]);
            let agenda_heading = text_center(&empty, "今天 · 11月26日");
            text_center(&empty, "当天暂无日程");
            // 紧凑月历列：年月与翻月按钮、7 列星期与两位日期均完整不截断，且为右侧日程腾出更宽空间
            let yr_pos = text_center(&empty, "2026年");
            let mo_pos = text_center(&empty, "11月");
            let prev_pos = text_center(&empty, "‹");
            let next_pos = text_center(&empty, "›");
            assert!(
                yr_pos.x < mo_pos.x && mo_pos.x < prev_pos.x && prev_pos.x < next_pos.x,
                "{preset:?} compact month header order"
            );
            let wd_xs: Vec<f32> = ["一", "二", "三", "四", "五", "六", "日"]
                .iter()
                .map(|wd| text_center(&empty, wd).x)
                .collect();
            assert!(
                wd_xs.windows(2).all(|w| w[0] < w[1]),
                "{preset:?} 7 weekday columns strictly left-to-right: {wd_xs:?}"
            );
            assert!(
                next_pos.x < 145.0 && wd_xs[6] < 145.0,
                "{preset:?} compact month grid stays inside 0.37 left column"
            );
            assert!(
                agenda_heading.x > next_pos.x,
                "{preset:?} agenda heading sits to the right of compact calendar"
            );
            text_center(&empty, "26");
            text_center(&empty, "30");
            assert!(
                find_text_center(&empty, "连接日历").is_none(),
                "{preset:?} should not render removed footer 连接日历"
            );
            assert!(
                find_text_center(&empty, "＋ 添加日程").is_none(),
                "{preset:?} should not render removed footer ＋ 添加日程"
            );
            let theme = calendar_page_theme(preset, &skin);
            assert_eq!(
                theme.panel.a(),
                if preset == DesktopSkinPreset::FluidCloud {
                    108
                } else {
                    255
                }
            );
            assert_eq!(theme.line.a(), 255);

            // 切换到次日：4 条日程同时完整展示、无截断，且显示单行「↶ 回今天」
            panel.calendar_selected_day = Some(next);
            let (list, _) = render_with(&mut panel, &calendar, vec![]);
            text_center(&list, "11月27日 周五");
            text_center(&list, "09:30 – 10:00");
            let back_today = text_center(&list, "↶ 回今天");
            let y1 = text_center(&list, "项目例会").y;
            let y2 = text_center(&list, "设计评审").y;
            let y3 = text_center(&list, "核对报价单").y;
            let y4 = text_center(&list, "周报同步").y;
            assert!(y1 < y2 && y2 < y3 && y3 < y4, "{preset:?} 4 events order");
            assert!(y4 < 150.0, "{preset:?} 4th event should sit inside visible card: y4={y4}");

            // 顶栏「＋ 新增」切入全页新建表单时自动落到当前选中日期
            let mut toggle_out = PawFrameOutput::default();
            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);
            assert!(panel.calendar_composer_open);
            let draft = ctx
                .data(|data| {
                    data.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID))
                })
                .unwrap();
            let expected_ymd = next.format("%Y-%m-%d").to_string();
            assert_eq!(draft.start_date, expected_ymd);
            assert_eq!(draft.end_date, expected_ymd);

            // 全页新建表单：5 行清晰排布、无月历网格、无「全天」、无底部格式提示、无「地点或会议链接」
            let (composer_frame, _) = render_with(&mut panel, &calendar, vec![]);
            text_center(&composer_frame, "名称");
            text_center(&composer_frame, "开始");
            text_center(&composer_frame, "结束");
            text_center(&composer_frame, "提醒");
            text_center(&composer_frame, "取消");
            text_center(&composer_frame, "保存到本机");
            assert!(find_text_center(&composer_frame, "全天").is_none());
            assert!(find_text_center(&composer_frame, "日期 年-月-日 · 时间 时:分").is_none());
            let r1 = text_center(&composer_frame, "不提醒");
            let r2 = text_center(&composer_frame, "准时");
            let r3 = text_center(&composer_frame, "提前5分");
            let r4 = text_center(&composer_frame, "提前15分");
            let r5 = text_center(&composer_frame, "提前30分");
            assert!((r1.y - r5.y).abs() < 2.0, "{preset:?} 5 remind chips on one row");
            assert!(
                r1.x < r2.x && r2.x < r3.x && r3.x < r4.x && r4.x < r5.x,
                "{preset:?} 5 remind chips left-to-right"
            );
            assert!(find_text_center(&composer_frame, "地点或会议链接（选填）").is_none());
            assert!(find_text_center(&composer_frame, "新建本机日程").is_none());
            assert!(find_text_center(&composer_frame, "11月27日").is_none());
            assert!(find_text_center(&composer_frame, "一").is_none());

            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);
            assert!(!panel.calendar_composer_open);
            // 先渲染一帧恢复月历与议程视图，再点击「↶ 回今天」
            render_with(&mut panel, &calendar, vec![]);

            // 点击「↶ 回今天」切回当天
            let pointer = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            render_with(
                &mut panel,
                &calendar,
                vec![egui::Event::PointerMoved(back_today), pointer(back_today, true)],
            );
            render_with(&mut panel, &calendar, vec![pointer(back_today, false)]);
            assert_eq!(panel.calendar_selected_day, Some(today));

            // 当天存在已结束日程时，「显示已结束」/「隐藏已结束」按实测宽度展示且不被截断省略
            let (with_ended, _) = render_with(&mut panel, &ended_calendar, vec![]);
            let show_ended_btn = text_center(&with_ended, "显示已结束");
            render_with(
                &mut panel,
                &ended_calendar,
                vec![
                    egui::Event::PointerMoved(show_ended_btn),
                    pointer(show_ended_btn, true),
                ],
            );
            render_with(&mut panel, &ended_calendar, vec![pointer(show_ended_btn, false)]);
            assert!(panel.calendar_show_ended);
            let (expanded_ended, _) = render_with(&mut panel, &ended_calendar, vec![]);
            text_center(&expanded_ended, "隐藏已结束");
            text_center(&expanded_ended, "晨会复盘");
        }
    }

    #[test]
    fn calendar_narrow_width_fits_all_scales_without_clipping() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let today = now.date_naive();
        let next = today.succ_opt().unwrap();
        let ended_ev = CalendarEvent {
            uid: "ended".into(),
            title: "晨会复盘".into(),
            start_unix: local_day_hms_ts(today, 9, 0),
            end_unix: Some(local_day_hms_ts(today, 9, 30)),
            source: CalendarSource::LocalJson,
            location: String::new(),
            all_day: false,
            reminder_mins: None,
            meeting_provider: Default::default(),
        };
        let next_ev = CalendarEvent {
            uid: "next".into(),
            title: "项目例会".into(),
            start_unix: local_day_hms_ts(next, 10, 0),
            end_unix: Some(local_day_hms_ts(next, 11, 0)),
            source: CalendarSource::LocalJson,
            location: String::new(),
            all_day: false,
            reminder_mins: Some(15),
            meeting_provider: Default::default(),
        };
        let cal = CalendarSnapshot {
            events: vec![ended_ev, next_ev],
            ..Default::default()
        };

        for scale in [0.65_f32, 1.0, 1.25] {
            let d_s = stage_ui_scale(scale).min(1.08);
            // Compact and large pages follow the shared width rule, including before the first frame.
            let expected_desired_w = (420.0 * d_s).clamp(360.0, 540.0);

            let mut panel = PawPanelState::default();
            panel.active_tab = PawTab::Calendar;
            let settings = Settings {
                stage_scale: scale,
                calendar_enabled: true,
                ..Default::default()
            };
            let expected_adaptive_w =
                (settings.paw_panel_width_pt.clamp(360.0, 520.0) * d_s).clamp(360.0, 540.0);
            let mut daily = DailyState::default();
            let weather = WeatherPairSnapshot::default();
            let clip = SafeClipboardService::start(false, || {});
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };

            // Verify sizing.rs uses unified width across Calendar / Stock / Todo / plugin / reminders
            assert!(
                (panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01,
                "scale={scale} desired unified calendar width"
            );
            assert!(
                (panel
                    .compute_adaptive_panel_size_pt(
                        &settings,
                        &daily,
                        now,
                        Pomodoro::Idle,
                        &weather,
                        &clip,
                        &[],
                        None,
                        None,
                        Some(&cal),
                    )
                    .x
                    - expected_adaptive_w)
                    .abs()
                    < 0.01,
                "scale={scale} adaptive unified calendar width"
            );

            panel.reminders_page_open = true;
            assert!((panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01);
            panel.reminders_page_open = false;

            panel.active_plugin_id = Some("demo".into());
            assert!((panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01);
            panel.active_plugin_id = None;

            panel.active_tab = PawTab::Todo;
            assert!((panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01);
            panel.active_tab = PawTab::Stock;
            assert!((panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01);
            panel.active_tab = PawTab::Calendar;

            // Render inside the compact unified Calendar body width (panel_w - chevron_pad * 2)
            let chevron_pad = if expected_adaptive_w >= 380.0 {
                36.0 * d_s
            } else {
                25.0 * d_s
            };
            let body_w = expected_adaptive_w - chevron_pad * 2.0;

            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::ClassicBlack, 888, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            set_active_drawer_scale(&ctx, d_s);

            let mut render_frame = |panel: &mut PawPanelState| {
                let mut out = PawFrameOutput::default();
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(body_w, 160.0 * d_s),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: Some(&cal),
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                panel.render_tab_calendar(ui, &body, &mut false, &mut out);
                            });
                    },
                );
                frame
            };

            // 1. Month grid + Today agenda (with 「显示已结束」)
            let today_frame = render_frame(&mut panel);
            let yr = text_rect(&today_frame, "2026年");
            let mo = text_rect(&today_frame, "11月");
            let prev = text_rect(&today_frame, "‹");
            let next_btn = text_rect(&today_frame, "›");
            assert!(
                yr.right() <= mo.left() + 0.5
                    && mo.right() <= prev.left() + 1.0
                    && prev.right() <= next_btn.left() + 1.0,
                "scale={scale} month header non-overlapping: yr={yr:?} mo={mo:?} prev={prev:?} next={next_btn:?}"
            );
            let wd_rects: Vec<Rect> = ["一", "二", "三", "四", "五", "六", "日"]
                .iter()
                .map(|wd| text_rect(&today_frame, wd))
                .collect();
            assert!(
                wd_rects.windows(2).all(|w| w[0].right() <= w[1].left() + 0.5),
                "scale={scale} 7 weekday columns non-overlapping"
            );
            text_rect(&today_frame, "26");
            text_rect(&today_frame, "30");
            let today_hdr = text_rect(&today_frame, "今天 · 11月26日");
            let show_ended = text_rect(&today_frame, "显示已结束");
            assert!(
                today_hdr.right() <= show_ended.left() + 0.5 && show_ended.right() <= body_w,
                "scale={scale} agenda heading & 显示已结束 fit without clipping: hdr={today_hdr:?} btn={show_ended:?} body_w={body_w}"
            );

            // 2. Next day agenda (with 「↶ 回今天」)
            panel.calendar_selected_day = Some(next);
            let next_frame = render_frame(&mut panel);
            let next_hdr = text_rect(&next_frame, "11月27日 周五");
            let back_btn = text_rect(&next_frame, "↶ 回今天");
            assert!(
                next_hdr.right() <= back_btn.left() + 0.5 && back_btn.right() <= body_w,
                "scale={scale} next-day heading & ↶ 回今天 fit without clipping"
            );

            // 3. Composer: no 「全天」, no format hint, all 5 reminder chips fit cleanly on Row 4
            let mut toggle_out = PawFrameOutput::default();
            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);
            let comp_frame = render_frame(&mut panel);
            assert!(find_text_center(&comp_frame, "全天").is_none());
            assert!(find_text_center(&comp_frame, "日期 年-月-日 · 时间 时:分").is_none());
            let chips: Vec<Rect> = ["不提醒", "准时", "提前5分", "提前15分", "提前30分"]
                .iter()
                .map(|lbl| text_rect(&comp_frame, lbl))
                .collect();
            assert!(
                chips.windows(2).all(|w| (w[0].center().y - w[1].center().y).abs() < 2.0),
                "scale={scale} 5 remind chips on one row"
            );
            assert!(
                chips.windows(2).all(|w| w[0].right() < w[1].left()),
                "scale={scale} 5 remind chips strictly separated: {chips:?}"
            );
            assert!(
                chips[4].right() <= body_w - 10.0 * d_s + 0.5,
                "scale={scale} 5th remind chip stays inside composer inner right: chip={:?} inner_right={}",
                chips[4],
                body_w - 10.0 * d_s
            );
            let save_rect = text_rect(&comp_frame, "保存到本机");
            assert!(
                save_rect.bottom() <= 146.0 * d_s,
                "scale={scale} composer footer fits inside 146pt height: save_rect={save_rect:?}"
            );
        }
    }

    fn collect_all_texts_in_shape(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                let s = text.galley.text();
                if !s.is_empty() {
                    out.push((
                        s.to_owned(),
                        text.galley.mesh_bounds.translate(text.pos.to_vec2()),
                    ));
                }
            }
            egui::Shape::Vec(items) => {
                for item in items {
                    collect_all_texts_in_shape(item, out);
                }
            }
            _ => {}
        }
    }

    fn collect_all_texts(frame: &egui::FullOutput) -> Vec<(String, Rect)> {
        let mut out = Vec::new();
        for clipped in &frame.shapes {
            collect_all_texts_in_shape(&clipped.shape, &mut out);
        }
        out
    }

    fn start_row_picker_button_centers(body_w: f32, d_s: f32, start_row_y: f32) -> (Pos2, Pos2) {
        let inner_left = 10.0 * d_s;
        let w = body_w - 20.0 * d_s;
        let label_w = 32.0 * d_s;
        let label_gap = 4.0 * d_s;
        let fields_left = inner_left + label_w + label_gap;
        let fields_w = (w - label_w - label_gap).max(160.0 * d_s);
        let col_gap = 6.0 * d_s;
        let date_w = (fields_w - col_gap) * 0.56;
        let time_w = (fields_w - col_gap - date_w).max(60.0 * d_s);
        let start_date_right = fields_left + date_w;
        let start_time_right = start_date_right + col_gap + time_w;
        (
            Pos2::new(start_date_right - 11.5 * d_s, start_row_y),
            Pos2::new(start_time_right - 11.5 * d_s, start_row_y),
        )
    }

    fn click_composer_pos(
        render: &mut impl FnMut(&mut PawPanelState, Vec<egui::Event>) -> egui::FullOutput,
        panel: &mut PawPanelState,
        pos: Pos2,
    ) -> egui::FullOutput {
        let ptr = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = render(panel, vec![egui::Event::PointerMoved(pos)]);
        let _ = render(panel, vec![egui::Event::PointerMoved(pos), ptr(true)]);
        let _ = render(panel, vec![egui::Event::PointerMoved(pos), ptr(false)]);
        render(panel, vec![])
    }

    #[test]
    fn calendar_composer_date_picker_selects_day_and_fits_without_overflow() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let initial_day = NaiveDate::from_ymd_opt(2026, 11, 15).unwrap();
        let cal = CalendarSnapshot::default();

        for scale in [0.65_f32, 1.0, 1.25] {
            let d_s = stage_ui_scale(scale).min(1.08);
            let settings = Settings {
                stage_scale: scale,
                calendar_enabled: true,
                ..Default::default()
            };
            let expected_w =
                (settings.paw_panel_width_pt.clamp(360.0, 520.0) * d_s).clamp(360.0, 540.0);
            let chevron_pad = if expected_w >= 380.0 {
                36.0 * d_s
            } else {
                25.0 * d_s
            };
            let body_w = expected_w - chevron_pad * 2.0;

            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::ClassicBlack, 888, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            set_active_drawer_scale(&ctx, d_s);

            let mut panel = PawPanelState::default();
            panel.active_tab = PawTab::Calendar;
            panel.calendar_selected_day = Some(initial_day);
            let mut daily = DailyState::default();
            let weather = WeatherPairSnapshot::default();
            let clip = SafeClipboardService::start(false, || {});
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };
            let mut toggle_out = PawFrameOutput::default();
            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);

            let mut render_events = |panel: &mut PawPanelState, events: Vec<egui::Event>| {
                let mut out = PawFrameOutput::default();
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(body_w, 160.0 * d_s),
                        )),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: Some(&cal),
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                panel.render_tab_calendar(ui, &body, &mut false, &mut out);
                            });
                    },
                )
            };

            let comp_frame = render_events(&mut panel, vec![]);
            let start_y = text_center(&comp_frame, "开始").y;
            let (date_btn_pos, _) = start_row_picker_button_centers(body_w, d_s, start_y);

            // 点击「开始」行 📅 打开月历日期选择器
            let picker_frame = click_composer_pos(&mut render_events, &mut panel, date_btn_pos);
            text_rect(&picker_frame, "开始日期");
            text_rect(&picker_frame, "2026年11月");
            text_rect(&picker_frame, "今天");
            text_rect(&picker_frame, "取消");
            for (txt, rect) in collect_all_texts(&picker_frame) {
                assert!(
                    rect.bottom() <= 146.0 * d_s + 0.5 && rect.right() <= body_w + 0.5,
                    "scale={scale} date picker text {txt:?} overflowed: {rect:?} limit=({body_w}, {})",
                    146.0 * d_s
                );
            }

            // 点击 20 日（2026年11月网格中唯一出现），更新 start_date 并自动推进 end_date 后关闭选择器
            let day20_pos = text_center(&picker_frame, "20");
            let _ = click_composer_pos(&mut render_events, &mut panel, day20_pos);
            let draft = ctx
                .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
                .unwrap();
            assert_eq!(draft.start_date, "2026-11-20");
            assert_eq!(draft.end_date, "2026-11-20");
            assert!(draft.picker.is_none());
            assert!(panel.calendar_composer_open);
        }
    }

    #[test]
    fn calendar_composer_time_wheel_picker_steps_via_click_and_wheel_and_fits() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let cal = CalendarSnapshot::default();

        for scale in [0.65_f32, 1.0, 1.25] {
            let d_s = stage_ui_scale(scale).min(1.08);
            let settings = Settings {
                stage_scale: scale,
                calendar_enabled: true,
                ..Default::default()
            };
            let expected_w =
                (settings.paw_panel_width_pt.clamp(360.0, 520.0) * d_s).clamp(360.0, 540.0);
            let chevron_pad = if expected_w >= 380.0 {
                36.0 * d_s
            } else {
                25.0 * d_s
            };
            let body_w = expected_w - chevron_pad * 2.0;

            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::ClassicBlack, 888, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            set_active_drawer_scale(&ctx, d_s);

            let mut panel = PawPanelState::default();
            panel.active_tab = PawTab::Calendar;
            let mut daily = DailyState::default();
            let weather = WeatherPairSnapshot::default();
            let clip = SafeClipboardService::start(false, || {});
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };
            let mut toggle_out = PawFrameOutput::default();
            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);

            let mut render_events = |panel: &mut PawPanelState, events: Vec<egui::Event>| {
                let mut out = PawFrameOutput::default();
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(body_w, 160.0 * d_s),
                        )),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: Some(&cal),
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                panel.render_tab_calendar(ui, &body, &mut false, &mut out);
                            });
                    },
                )
            };

            let comp_frame = render_events(&mut panel, vec![]);
            let start_y = text_center(&comp_frame, "开始").y;
            let (_, time_btn_pos) = start_row_picker_button_centers(body_w, d_s, start_y);

            // 点击「开始」行 🕐 打开双列时间滚轮（默认 15:00）
            let wheel_frame = click_composer_pos(&mut render_events, &mut panel, time_btn_pos);
            text_rect(&wheel_frame, "开始时间");
            text_rect(&wheel_frame, "小时");
            text_rect(&wheel_frame, "分钟");
            text_rect(&wheel_frame, ":");
            text_rect(&wheel_frame, "取消");
            text_rect(&wheel_frame, "完成");
            for h_lbl in ["13", "14", "15", "16", "17"] {
                text_rect(&wheel_frame, h_lbl);
            }
            for m_lbl in ["58", "59", "00", "01", "02"] {
                text_rect(&wheel_frame, m_lbl);
            }
            for (txt, rect) in collect_all_texts(&wheel_frame) {
                assert!(
                    rect.bottom() <= 146.0 * d_s + 0.5 && rect.right() <= body_w + 0.5,
                    "scale={scale} time wheel text {txt:?} overflowed: {rect:?} limit=({body_w}, {})",
                    146.0 * d_s
                );
            }

            // 1. 点击小时列可见行 "17" -> 直接步进到 17 时
            let hour17_pos = text_center(&wheel_frame, "17");
            let wheel_after_hour = click_composer_pos(&mut render_events, &mut panel, hour17_pos);
            let draft_mid = ctx
                .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
                .unwrap();
            assert_eq!(draft_mid.picker.unwrap().draft_hour, 17);

            // 2. 在分钟列上向下滚动滚轮 -> 分钟由 00 步进至 01
            let min00_pos = text_center(&wheel_after_hour, "00");
            let _ = render_events(&mut panel, vec![egui::Event::PointerMoved(min00_pos)]);
            let wheel_after_min = render_events(
                &mut panel,
                vec![
                    egui::Event::PointerMoved(min00_pos),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: Vec2::new(0.0, -1.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let draft_min = ctx
                .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
                .unwrap();
            assert_eq!(draft_min.picker.unwrap().draft_minute, 1);

            // 3. 点击「完成」写回 start_hm = "17:01"，同日自动推进 end_hm = "18:01" 并关闭选择器
            let done_pos = text_center(&wheel_after_min, "完成");
            let _ = click_composer_pos(&mut render_events, &mut panel, done_pos);
            let draft_done = ctx
                .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
                .unwrap();
            assert_eq!(draft_done.start_hm, "17:01");
            assert_eq!(draft_done.end_hm, "18:01");
            assert!(draft_done.picker.is_none());
            assert!(panel.calendar_composer_open);
        }
    }

    #[test]
    fn calendar_composer_picker_escape_closes_only_picker_and_preserves_composer() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let cal = CalendarSnapshot::default();
        let body_w = 348.0;
        let d_s = 1.0;

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::ClassicBlack, 888, false);
        crate::ui::theme::set_desktop_skin(&ctx, skin);
        set_active_drawer_scale(&ctx, d_s);

        let settings = Settings {
            calendar_enabled: true,
            ..Default::default()
        };
        let mut panel = PawPanelState::default();
        panel.active_tab = PawTab::Calendar;
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip = SafeClipboardService::start(false, || {});
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let mut toggle_out = PawFrameOutput::default();
        panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);

        let mut render_events = |panel: &mut PawPanelState, events: Vec<egui::Event>| {
            let mut out = PawFrameOutput::default();
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(body_w, 160.0),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: Some(&cal),
                                bag: &bag,
                                unreads_count: 0,
                            };
                            panel.render_tab_calendar(ui, &body, &mut false, &mut out);
                        });
                },
            )
        };

        let esc_ev = || egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };

        let comp_frame = render_events(&mut panel, vec![]);
        let start_y = text_center(&comp_frame, "开始").y;
        let (date_btn_pos, time_btn_pos) = start_row_picker_button_centers(body_w, d_s, start_y);

        // 打开日期选择器 -> 按 Escape 仅关闭选择器，保留编辑表单
        let _ = click_composer_pos(&mut render_events, &mut panel, date_btn_pos);
        assert!(ctx
            .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
            .unwrap()
            .picker
            .is_some());
        let after_esc1 = render_events(&mut panel, vec![esc_ev()]);
        assert!(panel.calendar_composer_open);
        assert!(ctx
            .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
            .unwrap()
            .picker
            .is_none());
        text_rect(&after_esc1, "保存到本机");

        // 打开时间滚轮 -> 按 Escape 仅关闭选择器，保留编辑表单
        let _ = click_composer_pos(&mut render_events, &mut panel, time_btn_pos);
        assert!(ctx
            .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
            .unwrap()
            .picker
            .is_some());
        let after_esc2 = render_events(&mut panel, vec![esc_ev()]);
        assert!(panel.calendar_composer_open);
        assert!(ctx
            .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
            .unwrap()
            .picker
            .is_none());
        text_rect(&after_esc2, "保存到本机");

        // 无选择器时按 Escape 关闭编辑表单
        let _ = render_events(&mut panel, vec![esc_ev()]);
        assert!(!panel.calendar_composer_open);
    }
}
