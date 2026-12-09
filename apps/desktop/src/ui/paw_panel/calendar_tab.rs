//! 日程分页：7×6 交互月历、当日日程流与本机日程内联新建/编辑表单。

mod agenda_month;
mod composer;
mod pickers;
#[cfg(test)]
mod tests;

use super::tab_helpers::{fit_single_line_galley, mix_tint};
use super::*;
use agenda_month::render_calendar_month;
use crate::assist::calendar::{month_start, CalendarEvent, CalendarSource};
use crate::config::DesktopSkinPreset;
use crate::ui::island_paint;
use crate::ui::theme::{tfont_w, Surface, TypeRole};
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

// ==================== 本机日程全页编辑器状态 ====================

const CALENDAR_COMPOSER_DRAFT_ID: &str = "peeko_calendar_composer_draft";

const REMIND_CHIPS: [(&str, crate::assist::calendar::CalendarReminderChoice); 5] = [
    ("不提醒", crate::assist::calendar::CalendarReminderChoice::Disabled),
    ("准时", crate::assist::calendar::CalendarReminderChoice::OnTime),
    ("提前5分", crate::assist::calendar::CalendarReminderChoice::BeforeMinutes(5)),
    ("提前15分", crate::assist::calendar::CalendarReminderChoice::BeforeMinutes(15)),
    ("提前30分", crate::assist::calendar::CalendarReminderChoice::BeforeMinutes(30)),
];

fn snap_new_default_remind_choice(
    default_remind: u32,
) -> crate::assist::calendar::CalendarReminderChoice {
    use crate::assist::calendar::CalendarReminderChoice as C;
    match default_remind {
        0 => C::Disabled,
        1..=9 => C::BeforeMinutes(5),
        10..=22 => C::BeforeMinutes(15),
        _ => C::BeforeMinutes(30),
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
    remind_choice: crate::assist::calendar::CalendarReminderChoice,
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
        let remind_choice = snap_new_default_remind_choice(default_remind);
        Self {
            uid: None,
            title: String::new(),
            start_date: ymd.clone(),
            end_date: ymd,
            start_hm: format!("{:02}:{:02}", rounded_start / 60, rounded_start % 60),
            end_hm: format!("{:02}:{:02}", rounded_end / 60, rounded_end % 60),
            remind_choice,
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
        // 原样保留已有日程的精确提醒设置（如提前 10/60/120 分钟或继承默认），绝不在打开编辑器时强行吸附改值（AI-07）
        Self {
            uid: Some(ev.uid.clone()),
            title: ev.title.clone(),
            start_date: start_day.format("%Y-%m-%d").to_string(),
            end_date: end_day.format("%Y-%m-%d").to_string(),
            start_hm,
            end_hm,
            remind_choice: ev.reminder_choice(),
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
}
