//! 音乐页单行/卡拉 OK 歌词排版原语、封面边框与播控按钮组件。

use super::karaoke::paint_karaoke_galley;
use super::super::music_theme::{MusicEmptyTheme, MusicPageTheme};
use super::super::*;
use crate::ui::island_paint::{self, PageDomainColors};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

pub(super) fn format_clean_artist_line(artist: &str) -> String {
    let artist = artist.trim();
    let parts: Vec<&str> = artist
        .split(['/', '、', ';', '；'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() > 1 {
        parts.join(" / ")
    } else {
        artist.to_owned()
    }
}

pub(super) fn paint_single_line_text(
    ui: &mut egui::Ui,
    text: &str,
    role: TypeRole,
    weight: Weight,
    ink: Color32,
    row_h: f32,
) {
    let s = active_drawer_scale(ui.ctx());
    let width = ui.available_width().max(1.0);
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        tfont_w(Surface::Panel, role, weight, s),
        ink,
        (width - 1.0).max(1.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.ctx().fonts(|f| f.layout_job(job));
    let h = galley.size().y.max(row_h);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    paint_crisp_galley(
        &ui.painter().with_clip_rect(rect),
        Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5),
        galley,
        ink,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_single_line_karaoke_text(
    ui: &mut egui::Ui,
    text: &str,
    role: TypeRole,
    weight: Weight,
    unsung: Color32,
    sung: Color32,
    row_h: f32,
    progress: f32,
) {
    let s = active_drawer_scale(ui.ctx());
    let width = ui.available_width().max(1.0);
    let font = tfont_w(Surface::Panel, role, weight, s);
    let wrap_w = (width - 1.0).max(1.0);
    let mut base_job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), unsung, wrap_w);
    base_job.wrap.max_rows = 1;
    base_job.wrap.break_anywhere = true;
    let base_galley = ui.ctx().fonts(|f| f.layout_job(base_job));
    let h = base_galley.size().y.max(row_h);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    let origin = Pos2::new(rect.left(), rect.center().y - base_galley.size().y * 0.5);
    if progress <= 0.001 {
        paint_crisp_galley(&ui.painter().with_clip_rect(rect), origin, base_galley, unsung);
        return;
    }
    let mut sung_job = egui::text::LayoutJob::simple(text.to_owned(), font, sung, wrap_w);
    sung_job.wrap.max_rows = 1;
    sung_job.wrap.break_anywhere = true;
    let sung_galley = ui.ctx().fonts(|f| f.layout_job(sung_job));
    paint_karaoke_galley(
        ui.painter(),
        origin,
        base_galley,
        unsung,
        sung_galley,
        sung,
        rect,
        progress,
        false,
    );
}

pub(super) fn music_lyric_text(ui: &mut egui::Ui, text: &str, row_limit: usize, ink: Color32, s: f32) {
    let width = ui.available_width().max(1.0);
    let font = tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, s);
    let mut job =
        egui::text::LayoutJob::simple(text.to_owned(), font, ink, (width - 1.0).max(1.0));
    job.wrap.max_rows = row_limit;
    job.wrap.break_anywhere = true;
    let galley = ui.ctx().fonts(|fonts| fonts.layout_job(job));
    let height = galley.size().y.max(16.5 * s);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    paint_crisp_galley(
        &ui.painter().with_clip_rect(rect),
        Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5),
        galley,
        ink,
    );
}

pub(super) fn music_karaoke_lyric_text(
    ui: &mut egui::Ui,
    text: &str,
    row_limit: usize,
    unsung: Color32,
    sung: Color32,
    progress: f32,
    s: f32,
) {
    let width = ui.available_width().max(1.0);
    let font = tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, s);
    let wrap_w = (width - 1.0).max(1.0);
    let mut base_job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), unsung, wrap_w);
    base_job.wrap.max_rows = row_limit;
    base_job.wrap.break_anywhere = true;
    let base_galley = ui.ctx().fonts(|fonts| fonts.layout_job(base_job));
    let height = base_galley.size().y.max(16.5 * s);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let origin = Pos2::new(rect.left(), rect.center().y - base_galley.size().y * 0.5);
    if progress <= 0.001 {
        paint_crisp_galley(&ui.painter().with_clip_rect(rect), origin, base_galley, unsung);
        return;
    }
    let mut sung_job = egui::text::LayoutJob::simple(text.to_owned(), font, sung, wrap_w);
    sung_job.wrap.max_rows = row_limit;
    sung_job.wrap.break_anywhere = true;
    let sung_galley = ui.ctx().fonts(|fonts| fonts.layout_job(sung_job));
    paint_karaoke_galley(
        ui.painter(),
        origin,
        base_galley,
        unsung,
        sung_galley,
        sung,
        rect,
        progress,
        false,
    );
}

pub(super) fn music_inline_action_btn(
    ui: &mut egui::Ui,
    label: &str,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, s),
        skin.text_secondary,
    );
    let h = 16.5 * s;
    let w = g.size().x + 9.0 * s;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if resp.hovered() {
        ui.painter().rect_filled(rect, h * 0.5, skin.neutral_chip_hover);
    }
    let fg = if resp.hovered() {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, fg);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn paint_music_cover_frame(
    painter: &egui::Painter,
    cover: Rect,
    corner: CornerRadius,
    theme: MusicPageTheme,
    s: f32,
) {
    painter.rect_filled(
        cover.translate(Vec2::new(0.0, 1.8 * s)).expand(0.6 * s),
        corner,
        Color32::from_black_alpha(28),
    );
    painter.rect(
        cover,
        corner,
        theme.text_primary.gamma_multiply(0.12),
        Stroke::new(s, theme.cover_border),
        egui::StrokeKind::Inside,
    );
}

pub(super) fn music_lyric_toggle_btn(
    ui: &mut egui::Ui,
    active: bool,
    s: f32,
    theme: MusicPageTheme,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(58.0 * s, 23.0 * s), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, "歌词")
    });
    let hovered = response.hovered() || response.has_focus();
    let fg = if active { theme.accent } else { theme.text_secondary };
    let fill = if active { theme.lyric_bg } else { fg.gamma_multiply(if hovered { 0.15 } else { 0.075 }) };
    let border = if active { theme.lyric_button_border } else { Color32::TRANSPARENT };
    ui.painter().rect(
        rect,
        8.0 * s,
        fill,
        Stroke::new(s, border),
        egui::StrokeKind::Inside,
    );
    let icon = rect.left_center() + Vec2::new(14.0 * s, 0.0);
    island_paint::paint_music_note_icon(ui.painter(), icon, 11.0 * s, fg);
    let galley = ui.painter().layout_no_wrap(
        "歌词".to_owned(),
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        fg,
    );
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rect.left() + 24.0 * s, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn paint_skip_btn(
    ui: &mut egui::Ui,
    dir: f32,
    s: f32,
    label: &str,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0 * s, 24.0 * s), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let hovered = resp.hovered() || resp.has_focus();
    let pressed = resp.is_pointer_button_down_on();
    if hovered {
        ui.painter()
            .circle_filled(rect.center(), 11.5 * s, skin.hover_fill);
    }
    let sk = s * if pressed { 0.91 } else { 1.0 };
    let center = rect.center();
    let ink = skin.text_primary;
    let triangle = vec![
        center + Vec2::new(-5.0 * sk * dir, -5.7 * sk),
        center + Vec2::new(4.0 * sk * dir, 0.0),
        center + Vec2::new(-5.0 * sk * dir, 5.7 * sk),
    ];
    ui.painter().add(egui::Shape::convex_polygon(triangle, ink, Stroke::NONE));
    ui.painter().rect_filled(
        Rect::from_center_size(center + Vec2::new(7.2 * sk * dir, 0.0), Vec2::new(1.7 * sk, 11.6 * sk)),
        0.7 * sk,
        ink,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn paint_play_morph_btn(
    ui: &mut egui::Ui,
    pause_t: f32,
    s: f32,
    label: &str,
    theme: MusicPageTheme,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0 * s, 32.0 * s), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let pressed = resp.is_pointer_button_down_on();
    let sk = s * if pressed { 0.91 } else { 1.0 };
    ui.painter().circle_filled(rect.center(), 15.5 * sk, theme.accent);
    if resp.hovered() || resp.has_focus() {
        ui.painter().circle_stroke(
            rect.center(),
            15.5 * sk,
            Stroke::new(s, theme.play_icon.gamma_multiply(0.32)),
        );
    }
    island_paint::paint_play_pause_morph(
        ui.painter(),
        rect.center(),
        14.2 * sk,
        pause_t,
        theme.play_icon,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn music_flat_pill(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    dom: &PageDomainColors,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, s),
        skin.text_primary,
    );
    let h = 20.0 * s;
    let w = galley.size().x + 12.0 * s;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, label)
    });
    let bg = if active {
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
    let fg = if active {
        dom.accent_pill_fg
    } else if resp.hovered() {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    ui.painter().rect_filled(rect, h * 0.5, bg);
    paint_crisp_galley(ui.painter(), rect.center() - galley.size() * 0.5, galley, fg);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn music_volume_button(
    ui: &mut egui::Ui,
    volume: Option<(u32, bool)>,
    selected: bool,
    s: f32,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let (label, muted) = match volume {
        Some((_, true)) => ("静音".into(), true),
        Some((pct, false)) => (format!("{pct}%"), pct == 0),
        None => ("音量".into(), false),
    };
    let ink = if selected { skin.text_primary } else { skin.text_secondary };
    let galley = ui.painter().layout_no_wrap(
        label,
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        ink,
    );
    let width = (galley.size().x + 22.5 * s).min(ui.available_width().max(38.0 * s));
    let h = 22.0 * s;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, h), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "播放器音量")
    });
    let painter = ui.painter();
    if selected || response.hovered() {
        painter.rect_filled(rect, h * 0.5, skin.hover_fill);
    }
    let draw_ink = if selected || response.hovered() {
        skin.text_primary
    } else {
        ink
    };
    let spk_center = Pos2::new(rect.left() + 8.5 * s, rect.center().y);
    island_paint::paint_speaker_icon(painter, spk_center, muted, draw_ink, 0.76 * s);
    paint_crisp_galley(
        &painter.with_clip_rect(rect),
        Pos2::new(
            rect.left() + 17.5 * s,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        draw_ink,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn transport_cluster_layout(row_rect: Rect, left_used: f32, volume_left: f32, s: f32) -> (Rect, f32) {
    let control_w = 88.0 * s;
    let avail_mid = (volume_left - left_used - 8.0 * s).max(control_w);
    let gap_mid = ((avail_mid - control_w) * 0.5).min(20.0 * s);
    let cluster_w = control_w + gap_mid * 2.0;
    let min_cx = left_used + 4.0 * s + cluster_w * 0.5;
    let max_cx = (volume_left - 4.0 * s - cluster_w * 0.5).max(min_cx);
    let center_x = row_rect.center().x.clamp(min_cx, max_cx);
    let center_r = Rect::from_center_size(
        Pos2::new(center_x, row_rect.center().y),
        Vec2::new(cluster_w, row_rect.height()),
    );
    (center_r, gap_mid)
}

pub(super) fn music_lyric_toggle_btn_dimmed(ui: &mut egui::Ui, s: f32, theme: MusicEmptyTheme) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(58.0 * s, 23.0 * s), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, "歌词"));
    ui.painter().rect_filled(rect, 8.0 * s, theme.pill_fill);
    let icon = rect.left_center() + Vec2::new(14.0 * s, 0.0);
    island_paint::paint_music_note_icon(ui.painter(), icon, 11.0 * s, theme.control_ink);
    let galley = ui.painter().layout_no_wrap(
        "歌词".to_owned(),
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        theme.control_ink,
    );
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rect.left() + 24.0 * s, rect.center().y - galley.size().y * 0.5),
        galley,
        theme.control_ink,
    );
}

pub(super) fn paint_idle_skip_btn(ui: &mut egui::Ui, dir: f32, s: f32, label: &str, ink: Color32) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0 * s, 24.0 * s), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, label));
    let center = rect.center();
    let triangle = vec![
        center + Vec2::new(-5.0 * s * dir, -5.7 * s),
        center + Vec2::new(4.0 * s * dir, 0.0),
        center + Vec2::new(-5.0 * s * dir, 5.7 * s),
    ];
    ui.painter().add(egui::Shape::convex_polygon(triangle, ink, Stroke::NONE));
    ui.painter().rect_filled(
        Rect::from_center_size(center + Vec2::new(7.2 * s * dir, 0.0), Vec2::new(1.7 * s, 11.6 * s)),
        0.7 * s,
        ink,
    );
}

pub(super) fn paint_idle_play_btn(ui: &mut egui::Ui, s: f32, theme: MusicEmptyTheme) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0 * s, 32.0 * s), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, "播放"));
    ui.painter().circle_filled(rect.center(), 15.5 * s, theme.play_fill);
    island_paint::paint_play_pause_morph(
        ui.painter(),
        rect.center(),
        14.2 * s,
        0.0,
        theme.play_icon,
    );
}

pub(super) fn music_volume_button_dimmed(ui: &mut egui::Ui, s: f32, ink: Color32) -> Rect {
    let galley = ui.painter().layout_no_wrap(
        "音量".to_owned(),
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        ink,
    );
    let width = (galley.size().x + 22.5 * s).min(ui.available_width().max(38.0 * s));
    let h = 22.0 * s;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, "播放器音量"));
    let painter = ui.painter();
    let spk_center = Pos2::new(rect.left() + 8.5 * s, rect.center().y);
    island_paint::paint_speaker_icon(painter, spk_center, false, ink, 0.76 * s);
    paint_crisp_galley(
        &painter.with_clip_rect(rect),
        Pos2::new(
            rect.left() + 17.5 * s,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        ink,
    );
    rect
}
