//! Shared settings controls and the desktop skin preview.

use crate::assist::open_file_or_reveal;
use crate::assist::safe_clipboard::SafeClipboardService;
use crate::care::WeatherPairSnapshot;
use crate::config::{
    DailyState, DesktopSkinPreset, PawTab, PawTopShape, Settings,
};
use crate::ui::paw_panel::PawPanelState;
use crate::ui::settings_view::SettingsSyncFlags;
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    active_desktop_skin, paint_crisp_galley, paint_fabric_paw_cushion,
    paint_selection_check_badge, paint_top_island_shell, resolve_effective_desktop_skin,
    set_desktop_skin, settings_dropdown, sfont, sfont_w, system_prefers_dark, tfont,
    themed_chip_button, DesktopSkinPalette, PawCushionStyle, SettingsPalette, Surface, TypeRole,
    Weight,
};
use chrono::{DateTime, Local, Timelike};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use pawkit_core::{parse_hex_rgba, themes_dir, PawThemePack};

pub(crate) fn collapsible_drawer_header(
    ui: &mut egui::Ui,
    title: &str,
    summary: &str,
    open: &mut bool,
    pal: &SettingsPalette,
) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    let bg = if resp.hovered() {
        pal.control_hover
    } else {
        pal.subtle_bg
    };
    ui.painter().rect_filled(rect, 9.5, bg);
    ui.painter().rect_stroke(
        rect,
        9.5,
        Stroke::new(0.85_f32, if *open { pal.input_border } else { pal.divider }),
        StrokeKind::Inside,
    );

    // 左侧精致矢量折线箭头
    let cx = rect.left() + 14.5;
    let cy = rect.center().y;
    let chev_col = if *open || resp.hovered() {
        pal.caramel
    } else {
        pal.muted
    };
    let st = Stroke::new(1.55_f32, chev_col);
    if *open {
        ui.painter()
            .line_segment([Pos2::new(cx - 3.6, cy - 1.6), Pos2::new(cx, cy + 2.0)], st);
        ui.painter()
            .line_segment([Pos2::new(cx, cy + 2.0), Pos2::new(cx + 3.6, cy - 1.6)], st);
    } else {
        ui.painter()
            .line_segment([Pos2::new(cx - 1.6, cy - 3.6), Pos2::new(cx + 2.0, cy)], st);
        ui.painter()
            .line_segment([Pos2::new(cx + 2.0, cy), Pos2::new(cx - 1.6, cy + 3.6)], st);
    }

    let tg = ui
        .painter()
        .layout_no_wrap(title.to_string(), sfont_w(TypeRole::Callout, Weight::Medium), pal.text);
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rect.left() + 27.0, rect.center().y - tg.size().y * 0.5),
        tg,
        pal.text,
    );

    if !summary.is_empty() {
        let sg = ui
            .painter()
            .layout_no_wrap(summary.to_string(), sfont(TypeRole::Footnote), pal.muted);
        let sx = (rect.right() - 12.0 - sg.size().x).max(rect.left() + 170.0);
        if sx + sg.size().x <= rect.right() - 6.0 {
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(sx, rect.center().y - sg.size().y * 0.5),
                sg,
                pal.muted,
            );
        }
    }

    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        *open = !*open;
    }
}

/// Card-free inline theme-pack strip and 1:1 live desktop preview studio (omits the 8 swatches already shown above).
#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn render_live_desktop_studio_inline(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    now: DateTime<Local>,
    settings: &mut Settings,
    daily: &DailyState,
    weather: &WeatherPairSnapshot,
    clip_svc: &SafeClipboardService,
    theme_packs: &[PawThemePack],
    studio_dark_wallpaper: &mut bool,
    studio_preview_tab: &mut PawTab,
    studio_daylight_minute: &mut Option<u16>,
    flags: &mut SettingsSyncFlags,
) {
    let preview_id = egui::Id::new("desktop_skin_preview_inline");
    let mut open = ui.ctx().data_mut(|d| d.get_temp::<bool>(preview_id).unwrap_or(true));

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        render_theme_pack_strip(ui, pal, settings, theme_packs, flags);

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("1:1 实时预览")
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if open { "收起预览" } else { "预览效果" };
                if themed_chip_button(ui, label, open, pal).clicked() {
                    open = !open;
                    ui.ctx().data_mut(|d| d.insert_temp(preview_id, open));
                }
            });
        });

        if open {
            render_live_preview_controls_and_stage(
                ui,
                pal,
                now,
                settings,
                daily,
                weather,
                clip_svc,
                theme_packs,
                studio_dark_wallpaper,
                studio_preview_tab,
                studio_daylight_minute,
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_live_preview_controls_and_stage(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    now: DateTime<Local>,
    settings: &Settings,
    daily: &DailyState,
    weather: &WeatherPairSnapshot,
    clip_svc: &SafeClipboardService,
    theme_packs: &[PawThemePack],
    studio_dark_wallpaper: &mut bool,
    studio_preview_tab: &mut PawTab,
    studio_daylight_minute: &mut Option<u16>,
) {
    let tabs = settings.effective_paw_enabled_tabs();
    if !tabs.contains(studio_preview_tab) {
        *studio_preview_tab = tabs.first().copied().unwrap_or(PawTab::Music);
    }
    let tab_opts: Vec<(PawTab, &str)> = tabs.iter().map(|&t| (t, t.label())).collect();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(
            egui::RichText::new("预览页面")
                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                .color(pal.text),
        );
        let _ = settings_dropdown(
            ui,
            "desktop_skin_preview_tab",
            studio_preview_tab,
            &tab_opts,
            132.0,
            pal,
        );
        let label = if *studio_dark_wallpaper {
            "切换浅色壁纸"
        } else {
            "切换深色壁纸"
        };
        if themed_chip_button(ui, label, false, pal).clicked() {
            *studio_dark_wallpaper = !*studio_dark_wallpaper;
        }
        let custom_active_now = settings
            .custom_theme_pack_id
            .as_deref()
            .is_some_and(|id| theme_packs.iter().any(|p| p.id == id));
        if !custom_active_now && settings.desktop_skin == DesktopSkinPreset::FollowDaylight {
            ui.add_space(4.0);
            for (lbl, phase) in [
                ("当前", None),
                ("清晨", Some(480u16)),
                ("午后", Some(720)),
                ("日暮", Some(1095)),
                ("夜间", Some(1350)),
            ] {
                if themed_chip_button(ui, lbl, *studio_daylight_minute == phase, pal).clicked() {
                    *studio_daylight_minute = phase;
                }
            }
        }
    });
    ui.add_space(8.0);
    render_desktop_preview(
        ui,
        now,
        settings,
        daily,
        weather,
        clip_svc,
        theme_packs,
        *studio_dark_wallpaper,
        *studio_preview_tab,
        *studio_daylight_minute,
    );
}

/// Choose a desktop skin and open a live comparison against light or dark wallpaper.
#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn render_live_desktop_studio(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    now: DateTime<Local>,
    settings: &mut Settings,
    daily: &DailyState,
    weather: &WeatherPairSnapshot,
    clip_svc: &SafeClipboardService,
    theme_packs: &[PawThemePack],
    studio_dark_wallpaper: &mut bool,
    studio_preview_tab: &mut PawTab,
    studio_daylight_minute: &mut Option<u16>,
    flags: &mut SettingsSyncFlags,
) {
    let preview_id = ui.id().with("desktop_skin_preview");
    let mut open = ui.ctx().data_mut(|d| d.get_temp::<bool>(preview_id).unwrap_or(true));
    let active_custom_pack = settings
        .custom_theme_pack_id
        .as_deref()
        .and_then(|id| theme_packs.iter().find(|p| p.id == id));
    let using_custom_pack = active_custom_pack.is_some();

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("桌面皮肤")
                .font(sfont(TypeRole::Title2))
                .color(pal.text),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if open { "收起预览" } else { "预览效果" };
            if themed_chip_button(ui, label, open, pal).clicked() {
                open = !open;
                ui.ctx().data_mut(|d| d.insert_temp(preview_id, open));
            }
        });
    });
    ui.add_space(6.0);

    egui::Frame::NONE
        .fill(pal.card_bg)
        .corner_radius(12.0)
        .stroke(Stroke::new(0.9_f32, pal.border))
        .inner_margin(egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let total_w = ui.available_width();
            let gap = 8.0_f32;
            let cols: usize = if total_w >= 340.0 { 4 } else { 2 };
            let swatch_w = ((total_w - (cols.saturating_sub(1) as f32) * gap - 0.5)
                / cols as f32)
                .floor()
                .max(64.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for row in DesktopSkinPreset::ALL.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for &preset in row {
                            let selected = !using_custom_pack && settings.desktop_skin == preset;
                            let (rect, response) =
                                ui.allocate_exact_size(Vec2::new(swatch_w, 72.0), Sense::click());
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    true,
                                    selected,
                                    preset.label(),
                                )
                            });
                            let painter = ui.painter();
                            let skin = DesktopSkinPalette::resolve(preset, 720, false);
                            let fill = if selected {
                                pal.selected_pill
                            } else if response.hovered() {
                                pal.control_hover
                            } else {
                                pal.subtle_bg
                            };
                            if selected {
                                painter.rect_filled(
                                    rect.translate(Vec2::new(0.0, 1.2)),
                                    10.0,
                                    pal.selected_pill_shadow,
                                );
                            }
                            painter.rect_filled(rect, 10.0, fill);
                            let bd = if selected || response.has_focus() {
                                Stroke::new(1.5_f32, pal.caramel)
                            } else if response.hovered() {
                                Stroke::new(1.0_f32, pal.input_border)
                            } else {
                                Stroke::new(0.85_f32, pal.divider)
                            };
                            painter.rect_stroke(rect, 10.0, bd, StrokeKind::Inside);

                            let sample = Rect::from_min_max(
                                rect.min + Vec2::new(6.0, 6.0),
                                Pos2::new(rect.right() - 6.0, rect.top() + 42.0),
                            );
                            if preset == DesktopSkinPreset::FollowDaylight {
                                let phases = [480u16, 720, 1095, 1350];
                                let width = sample.width() / phases.len() as f32;
                                for (index, minute) in phases.into_iter().enumerate() {
                                    let variant = DesktopSkinPalette::resolve(preset, minute, false);
                                    let chip = Rect::from_min_size(
                                        sample.min + Vec2::new(width * index as f32, 0.0),
                                        Vec2::new((width - 1.2).max(4.0), sample.height()),
                                    );
                                    painter.rect_filled(chip, 5.5, variant.surface);
                                    painter.circle_filled(chip.center(), 3.3, variant.caramel);
                                }
                            } else if preset == DesktopSkinPreset::LiquidGlass {
                                // iOS 26 液态玻璃专属色卡：冷天蓝环境光斑 + 通透白玻璃层 + 曲面顶部高光 + 棱镜白边 + 透明药丸
                                let sample_painter = painter.with_clip_rect(sample.intersect(painter.clip_rect()));
                                sample_painter.rect_filled(sample, 6.5, Color32::from_rgb(220, 236, 252));
                                sample_painter.circle_filled(
                                    Pos2::new(sample.left() + 18.0, sample.center().y),
                                    11.0,
                                    Color32::from_rgba_unmultiplied(64, 158, 255, 86),
                                );
                                sample_painter.circle_filled(
                                    Pos2::new(sample.right() - 16.0, sample.center().y + 2.0),
                                    10.5,
                                    Color32::from_rgba_unmultiplied(120, 210, 255, 78),
                                );
                                sample_painter.circle_filled(
                                    Pos2::new(sample.center().x + 2.0, sample.center().y - 4.0),
                                    9.0,
                                    Color32::from_rgba_unmultiplied(170, 192, 255, 58),
                                );
                                // 半透水晶玻璃主体层（iOS 26 均匀透底 + 非对称菲涅尔折光边）
                                sample_painter.rect_filled(
                                    sample,
                                    6.5,
                                    Color32::from_rgba_unmultiplied(246, 250, 255, 152),
                                );
                                if let Some(rim) = crate::ui::theme::build_ios26_fresnel_rim_mesh(
                                    sample,
                                    6.5,
                                    1.6,
                                    0.95,
                                    1.0,
                                    crate::ui::theme::LiquidGlassLightState::default(),
                                    true,
                                ) {
                                    painter.add(rim);
                                }
                                painter.rect_stroke(
                                    sample,
                                    6.5,
                                    Stroke::new(0.75_f32, Color32::from_rgba_unmultiplied(18, 34, 64, 28)),
                                    StrokeKind::Outside,
                                );
                                // 清透液态玻璃胶囊槽与 iOS 26 浮动透镜药丸
                                let well = Rect::from_center_size(
                                    Pos2::new(sample.center().x + 4.0, sample.center().y),
                                    Vec2::new(sample.width() * 0.64, 14.0),
                                );
                                painter.rect_filled(
                                    well,
                                    7.0,
                                    Color32::from_rgba_unmultiplied(238, 245, 255, 118),
                                );
                                let pill = Rect::from_min_size(
                                    well.min + Vec2::new(2.0, 2.0),
                                    Vec2::new(well.width() * 0.44, 10.0),
                                );
                                crate::ui::theme::paint_ios26_glass_droplet(
                                    painter,
                                    pill,
                                    5.0,
                                    0.4,
                                    0.0,
                                    true,
                                    1.0,
                                    0.85,
                                );
                                let dot_pos = Pos2::new(sample.left() + 10.0, sample.center().y);
                                painter.circle_filled(
                                    dot_pos,
                                    5.8,
                                    Color32::from_rgba_unmultiplied(0, 122, 255, 58),
                                );
                                painter.circle_filled(dot_pos, 3.8, Color32::from_rgb(0, 122, 255));
                            } else {
                                painter.rect_filled(sample, 6.5, skin.surface);
                                if skin.is_fluid_cloud {
                                    painter.circle_filled(
                                        Pos2::new(sample.left() + 15.0, sample.center().y),
                                        13.0,
                                        Color32::from_rgba_unmultiplied(92, 200, 255, 58),
                                    );
                                    painter.circle_filled(
                                        Pos2::new(sample.right() - 14.0, sample.center().y + 3.0),
                                        9.5,
                                        Color32::from_rgba_unmultiplied(150, 132, 255, 34),
                                    );
                                } else if preset == DesktopSkinPreset::SakuraMist {
                                    painter.circle_filled(
                                        Pos2::new(sample.left() + 15.0, sample.center().y - 1.0),
                                        11.5,
                                        Color32::from_rgba_unmultiplied(238, 152, 184, 52),
                                    );
                                    painter.circle_filled(
                                        Pos2::new(sample.right() - 14.0, sample.center().y + 3.0),
                                        8.5,
                                        Color32::from_rgba_unmultiplied(196, 59, 106, 26),
                                    );
                                }
                                if skin.outer_border.a() > 0 {
                                    painter.rect_stroke(
                                        sample,
                                        6.5,
                                        Stroke::new(0.75_f32, skin.outer_border),
                                        StrokeKind::Inside,
                                    );
                                }
                                let well = Rect::from_center_size(
                                    Pos2::new(sample.center().x + 4.0, sample.center().y),
                                    Vec2::new(sample.width() * 0.64, 14.0),
                                );
                                painter.rect_filled(well, 7.0, skin.segmented_well);
                                let pill = Rect::from_min_size(
                                    well.min + Vec2::new(2.0, 2.0),
                                    Vec2::new(well.width() * 0.44, 10.0),
                                );
                                painter.rect_filled(pill, 5.0, skin.selected_pill);
                                let dot_pos = Pos2::new(sample.left() + 10.0, sample.center().y);
                                if skin.is_fluid_cloud {
                                    painter.circle_filled(
                                        dot_pos,
                                        6.0,
                                        Color32::from_rgba_unmultiplied(92, 200, 255, 78),
                                    );
                                } else if preset == DesktopSkinPreset::SakuraMist {
                                    painter.circle_filled(
                                        dot_pos,
                                        5.8,
                                        Color32::from_rgba_unmultiplied(196, 59, 106, 48),
                                    );
                                }
                                let dot_col = if preset == DesktopSkinPreset::SakuraMist {
                                    skin.primary_button_fill
                                } else {
                                    skin.caramel
                                };
                                painter.circle_filled(dot_pos, 3.8, dot_col);
                            }
                            if selected {
                                paint_selection_check_badge(
                                    painter,
                                    Pos2::new(rect.right() - 11.0, rect.top() + 11.0),
                                    7.2,
                                    pal.caramel,
                                );
                            }
                            painter.text(
                                Pos2::new(rect.center().x, rect.bottom() - 14.5),
                                egui::Align2::CENTER_CENTER,
                                preset.label(),
                                sfont_w(
                                    TypeRole::Footnote,
                                    if selected {
                                        Weight::Medium
                                    } else {
                                        Weight::Regular
                                    },
                                ),
                                if selected { pal.caramel } else { pal.text },
                            );
                            if response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                                && (!selected || settings.custom_theme_pack_id.is_some())
                            {
                                let had_custom = settings.custom_theme_pack_id.take().is_some();
                                settings.desktop_skin = preset;
                                flags.extra_commands.push(StageCommand::SelectThemePack(None));
                                if had_custom {
                                    flags.theme_pack_changed = true;
                                }
                                flags.settings_changed = true;
                            }
                        }
                    });
                }
            });

            ui.add_space(10.0);
            render_theme_pack_strip(ui, pal, settings, theme_packs, flags);

            if open {
                ui.add_space(12.0);
                render_live_preview_controls_and_stage(
                    ui,
                    pal,
                    now,
                    settings,
                    daily,
                    weather,
                    clip_svc,
                    theme_packs,
                    studio_dark_wallpaper,
                    studio_preview_tab,
                    studio_daylight_minute,
                );
            }
        });
}

fn render_theme_pack_strip(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    theme_packs: &[PawThemePack],
    flags: &mut SettingsSyncFlags,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        ui.label(
            egui::RichText::new("自定义主题包")
                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                .color(pal.text),
        );
        let hint = if theme_packs.is_empty() {
            "放入 .pawtheme.json 可扩展配色".to_owned()
        } else {
            format!("{} 款已加载", theme_packs.len())
        };
        ui.label(
            egui::RichText::new(hint)
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
        );
        if themed_chip_button(ui, "打开主题目录", false, pal).clicked() {
            let dir = themes_dir();
            let _ = std::fs::create_dir_all(&dir);
            open_file_or_reveal(&dir, false);
        }
        if themed_chip_button(ui, "生成示例主题", false, pal).clicked() {
            flags.extra_commands.push(StageCommand::ExportSampleThemePack);
        }
        if themed_chip_button(ui, "重新扫描", false, pal).clicked() {
            flags.extra_commands.push(StageCommand::ReloadThemePacks);
            flags.theme_pack_changed = true;
        }
    });

    if !theme_packs.is_empty() {
        ui.add_space(6.0);
        render_installed_theme_pack_chips(ui, pal, settings, theme_packs, flags);
    }
}

/// Compact inline selector for installed `.pawtheme` packs (rendered only when packs exist).
pub(crate) fn render_installed_theme_pack_chips(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    theme_packs: &[PawThemePack],
    flags: &mut SettingsSyncFlags,
) {
    if theme_packs.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(7.0, 6.0);
        ui.label(
            egui::RichText::new("自定义主题包")
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
        );
        for pack in theme_packs {
            let selected = settings.custom_theme_pack_id.as_deref() == Some(pack.id.as_str());
            if render_theme_pack_chip(ui, pack, selected, pal).clicked() && !selected {
                settings.custom_theme_pack_id = Some(pack.id.clone());
                flags
                    .extra_commands
                    .push(StageCommand::SelectThemePack(Some(pack.id.clone())));
                flags.theme_pack_changed = true;
                flags.settings_changed = true;
            }
        }
    });
}

fn render_theme_pack_chip(
    ui: &mut egui::Ui,
    pack: &PawThemePack,
    selected: bool,
    pal: &SettingsPalette,
) -> egui::Response {
    let max_chip_w = ui.available_width().clamp(92.0, 210.0);
    let left_pad = 25.0_f32;
    let right_pad = if selected { 27.0 } else { 11.0 };
    let max_text_w = (max_chip_w - left_pad - right_pad).max(32.0);
    let fg = if selected { pal.caramel } else { pal.text };
    let font = sfont_w(
        TypeRole::Callout,
        if selected { Weight::Medium } else { Weight::Regular },
    );
    let raw = ui.painter().layout_no_wrap(pack.name.clone(), font.clone(), fg);
    let galley = if raw.size().x <= max_text_w {
        raw
    } else {
        let mut job = egui::text::LayoutJob::single_section(
            pack.name.clone(),
            egui::text::TextFormat::simple(font, fg),
        );
        job.wrap.max_width = max_text_w;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        ui.painter().layout_job(job)
    };
    let desired = Vec2::new((left_pad + galley.size().x + right_pad).min(max_chip_w), 28.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &pack.name)
    });
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            pal.caramel_soft
        } else if resp.hovered() {
            pal.control_hover
        } else {
            pal.subtle_bg
        };
        ui.painter().rect_filled(rect, 8.5, fill);
        let stroke = if selected || resp.has_focus() {
            Stroke::new(1.25_f32, pal.caramel)
        } else if resp.hovered() {
            Stroke::new(1.0_f32, pal.input_border)
        } else {
            Stroke::new(1.0_f32, pal.divider)
        };
        ui.painter().rect_stroke(rect, 8.5, stroke, StrokeKind::Inside);

        let accent = parse_hex_rgba(&pack.accent)
            .map(|[r, g, b, _]| Color32::from_rgb(r, g, b))
            .unwrap_or(pal.caramel);
        let dot_pos = Pos2::new(rect.left() + 13.0, rect.center().y);
        ui.painter().circle_filled(dot_pos, 4.4, accent);
        ui.painter()
            .circle_stroke(dot_pos, 4.4, Stroke::new(0.75_f32, pal.divider));

        paint_crisp_galley(
            ui.painter(),
            Pos2::new(rect.left() + left_pad, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );

        if selected {
            paint_selection_check_badge(
                ui.painter(),
                Pos2::new(rect.right() - 13.0, rect.center().y),
                6.0,
                pal.caramel,
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
fn render_desktop_preview(
    ui: &mut egui::Ui,
    now: DateTime<Local>,
    settings: &Settings,
    daily: &DailyState,
    weather: &WeatherPairSnapshot,
    clip_svc: &SafeClipboardService,
    theme_packs: &[PawThemePack],
    dark_wallpaper: bool,
    tab: PawTab,
    daylight_minute: Option<u16>,
) {
    let minute = daylight_minute.unwrap_or_else(|| (now.hour() * 60 + now.minute()) as u16);
    let system_dark = if daylight_minute.is_some() {
        false
    } else {
        system_prefers_dark(ui.ctx())
    };
    let skin = settings
        .custom_theme_pack_id
        .as_deref()
        .and_then(|id| theme_packs.iter().find(|p| p.id == id))
        .map(|pack| {
            let mut pal = DesktopSkinPalette::from_theme_pack(pack);
            pal.apply_user_surface_overrides(
                settings.desktop_skin_opacity_pct,
                settings.desktop_skin_blur_override,
            );
            pal
        })
        .unwrap_or_else(|| resolve_effective_desktop_skin(ui.ctx(), settings, minute, system_dark));
    let paw = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    let mut panel = PawPanelState::default();
    panel.open_with_tab(Some(tab), settings.paw_default_tab);
    let mut preview_settings = settings.clone();
    preview_settings.paw_reduce_motion = true;
    preview_settings.stage_scale = 1.0;
    let size = panel.compute_adaptive_panel_size_pt(
        &preview_settings, daily, now, crate::care::Pomodoro::Idle, weather,
        clip_svc, &[], None, None, None,
    );
    let (stage, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), size.y + 58.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(stage.intersect(ui.clip_rect()));
    paint_mini_desktop_backdrop(&painter, stage, dark_wallpaper);

    let cap_w = 108.0_f32.min((stage.width() - 20.0).max(0.0));
    let cap = if settings.paw_top_shape == PawTopShape::Notch {
        Rect::from_min_size(
            Pos2::new(stage.center().x - cap_w * 0.5, stage.top()),
            Vec2::new(cap_w, 25.0),
        )
    } else {
        Rect::from_center_size(
            Pos2::new(stage.center().x, stage.top() + 20.0),
            Vec2::new(cap_w, 24.0),
        )
    };
    let mut preview_skin = skin;
    preview_skin.uses_backdrop_blur = false;
    if settings.paw_top_shape == PawTopShape::Notch {
        paint_preview_notch_shell(
            &painter,
            cap,
            7.5,
            10.0,
            &preview_skin,
            ui.ctx().pixels_per_point(),
        );
    } else if skin.is_fluid_cloud {
        let mut fc = crate::ui::island_paint::FluidCloud::new();
        fc.set_opacity_override(
            preview_skin
                .custom_opacity
                .then(|| f32::from(preview_skin.surface_glass.a()) / 255.0),
        );
        painter.add(fc.build_shaded_shell_mesh(cap, 12.0, 0.0, 1.0, ui.ctx().pixels_per_point()));
    } else {
        paint_top_island_shell(&painter, cap, 12.0, &preview_skin, 1.0, 1.0);
    }
    paint_fabric_paw_cushion(
        &painter,
        Pos2::new(cap.left() + 15.0, cap.center().y),
        18.0,
        &paw,
        0.0,
        false,
        1.0,
    );
    painter.text(
        Pos2::new(cap.left() + 32.0, cap.center().y),
        egui::Align2::LEFT_CENTER,
        now.format("%H:%M").to_string(),
        tfont(Surface::Capsule, TypeRole::Caption, 1.0),
        skin.text_primary,
    );

    let width = size.x.min((stage.width() - 22.0).max(0.0));
    let bag = Rect::from_min_size(
        Pos2::new(stage.center().x - width / 2.0, cap.bottom() + 8.0),
        Vec2::new(width, size.y + 8.0),
    );
    let ctx = ui.ctx().clone();
    let previous_skin = active_desktop_skin(&ctx);
    let previous_scale = crate::ui::theme::active_drawer_scale(&ctx);
    let previous_paw = crate::ui::theme::active_paw_color(&ctx);
    let previous_blur = crate::ui::theme::has_live_glass_blur(&ctx);
    set_desktop_skin(&ctx, preview_skin);
    crate::ui::theme::set_live_glass_blur(&ctx, false);
    let mut read_only = ui.new_child(
        egui::UiBuilder::new().id_salt(("desktop_preview", tab)).max_rect(bag).disabled(),
    );
    read_only.set_clip_rect(stage.intersect(ui.clip_rect()));
    read_only.keep_disabled_colors();
    let mut preview_daily = daily.clone();
    panel.render_settings_preview(
        &mut read_only, now, &preview_settings, &mut preview_daily, weather, clip_svc,
    );
    set_desktop_skin(&ctx, previous_skin);
    crate::ui::theme::set_active_drawer_scale(&ctx, previous_scale);
    crate::ui::theme::set_active_paw_color(&ctx, previous_paw);
    crate::ui::theme::set_live_glass_blur(&ctx, previous_blur);
}

fn paint_mini_desktop_backdrop(painter: &egui::Painter, rect: Rect, dark: bool) {
    let base = if dark {
        Color32::from_rgb(20, 25, 36)
    } else {
        Color32::from_rgb(222, 234, 245)
    };
    painter.rect_filled(rect, 11.0, base);

    // 柔和多层天光/夜幕氛围色带（纯矢量无噪点）
    let bands: [(f32, Color32); 3] = if dark {
        [
            (0.0, Color32::from_rgba_unmultiplied(38, 49, 72, 165)),
            (0.45, Color32::from_rgba_unmultiplied(29, 36, 52, 110)),
            (0.78, Color32::from_rgba_unmultiplied(18, 22, 32, 190)),
        ]
    } else {
        [
            (0.0, Color32::from_rgba_unmultiplied(198, 220, 242, 175)),
            (0.48, Color32::from_rgba_unmultiplied(238, 234, 226, 145)),
            (0.78, Color32::from_rgba_unmultiplied(245, 228, 210, 155)),
        ]
    };
    for (i, (y_frac, col)) in bands.iter().enumerate() {
        let top = rect.top() + rect.height() * *y_frac;
        let bot = if i + 1 < bands.len() {
            rect.top() + rect.height() * bands[i + 1].0
        } else {
            rect.bottom()
        };
        let r = Rect::from_min_max(Pos2::new(rect.left(), top), Pos2::new(rect.right(), bot));
        painter.rect_filled(
            r,
            CornerRadius {
                nw: if i == 0 { 11 } else { 0 },
                ne: if i == 0 { 11 } else { 0 },
                sw: if i + 1 == bands.len() { 11 } else { 0 },
                se: if i + 1 == bands.len() { 11 } else { 0 },
            },
            *col,
        );
    }

    // 两侧微弱桌面背景窗剪影（帮助直观评估桌面对比度）
    let ghost_col = if dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 11)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 78)
    };
    let left_win = Rect::from_min_max(
        Pos2::new(rect.left() + 12.0, rect.top() + 56.0),
        Pos2::new(rect.left() + 76.0, rect.bottom() - 20.0),
    );
    let right_win = Rect::from_min_max(
        Pos2::new(rect.right() - 76.0, rect.top() + 56.0),
        Pos2::new(rect.right() - 12.0, rect.bottom() - 20.0),
    );
    painter.rect_filled(left_win, 7.0, ghost_col);
    painter.rect_filled(right_win, 7.0, ghost_col);

    painter.rect_stroke(
        rect,
        11.0,
        Stroke::new(
            1.0_f32,
            if dark {
                Color32::from_rgb(42, 48, 62)
            } else {
                Color32::from_rgb(208, 214, 224)
            },
        ),
        StrokeKind::Inside,
    );
}

/// 绘制贴顶凹肩「刘海态」百宝袋预览壳体（顶部齐平 `rect.top()`，左右向外平滑过渡凹耳，底角圆润）。
pub(crate) fn paint_preview_notch_shell(
    painter: &egui::Painter,
    rect: Rect,
    ear_r: f32,
    bottom_r: f32,
    skin: &DesktopSkinPalette,
    _ppp: f32,
) {
    let ear = ear_r.clamp(3.0, (rect.height() * 0.45).max(3.0));
    let br = bottom_r
        .clamp(4.0, (rect.width() * 0.4).min(rect.height() * 0.65).max(4.0));
    let br_u8 = br.round().clamp(1.0, 255.0) as u8;

    let fill = if skin.custom_opacity {
        skin.surface_glass
    } else if skin.is_borderless_black {
        Color32::BLACK
    } else if skin.is_liquid_glass {
        Color32::from_rgba_unmultiplied(
            skin.surface.r(),
            skin.surface.g(),
            skin.surface.b(),
            218,
        )
    } else if skin.is_fluid_cloud {
        Color32::from_rgb(30, 34, 46)
    } else {
        skin.surface
    };

    // 底部柔和环境投影（非纯黑皮肤生效）
    if !skin.is_borderless_black && skin.shadow_rgba.a() > 0 {
        let shadow_rect = Rect::from_min_max(
            Pos2::new(rect.left() + 1.0, rect.top() + 2.0),
            Pos2::new(rect.right() - 1.0, rect.bottom() + 2.2),
        );
        painter.rect_filled(
            shadow_rect,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: br_u8,
                se: br_u8,
            },
            crate::ui::theme::linear_scale_alpha(
                skin.shadow_rgba,
                (f32::from((skin.shadow_rgba.a() / 2).max(16)) / f32::from(skin.shadow_rgba.a()))
                    .min(1.0),
            ),
        );
    }

    // 主体圆底矩形（顶边平直贴顶）
    painter.rect_filled(
        rect,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: br_u8,
            se: br_u8,
        },
        fill,
    );

    // 左/右贴顶凹肩三角扇 Mesh（与主体严丝合缝）
    const EAR_SEGS: usize = 10;
    let mut ear_mesh = egui::Mesh::default();
    let add_ear_fan = |mesh: &mut egui::Mesh,
                       corner: Pos2,
                       arc_center: Pos2,
                       a0: f32,
                       a1: f32,
                       col: Color32| {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, col);
        for i in 0..=EAR_SEGS {
            let a = a0 + (a1 - a0) * (i as f32 / EAR_SEGS as f32);
            mesh.colored_vertex(arc_center + Vec2::new(a.cos(), a.sin()) * ear, col);
        }
        for i in 0..EAR_SEGS as u32 {
            mesh.add_triangle(base, base + 1 + i, base + 2 + i);
        }
    };
    add_ear_fan(
        &mut ear_mesh,
        Pos2::new(rect.left() + 0.4, rect.top()),
        Pos2::new(rect.left() - ear, rect.top() + ear),
        -std::f32::consts::FRAC_PI_2,
        0.0,
        fill,
    );
    add_ear_fan(
        &mut ear_mesh,
        Pos2::new(rect.right() - 0.4, rect.top()),
        Pos2::new(rect.right() + ear, rect.top() + ear),
        std::f32::consts::PI,
        std::f32::consts::PI + std::f32::consts::FRAC_PI_2,
        fill,
    );
    painter.add(egui::Shape::mesh(ear_mesh));

    // 流光幻彩 / 液态玻璃专属内部氛围微光
    if skin.is_fluid_cloud {
        let clip_p = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        clip_p.circle_filled(
            Pos2::new(rect.left() + rect.width() * 0.28, rect.center().y),
            rect.height() * 0.72,
            Color32::from_rgba_unmultiplied(84, 152, 244, 62),
        );
        clip_p.circle_filled(
            Pos2::new(rect.left() + rect.width() * 0.72, rect.center().y + 1.0),
            rect.height() * 0.68,
            Color32::from_rgba_unmultiplied(156, 98, 224, 58),
        );
    } else if skin.is_liquid_glass {
        let clip_p = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        clip_p.rect_filled(
            Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.center().y)),
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(255, 255, 255, 68),
        );
    }

    // 连续凹肩轮廓描边（浅色/磨砂/液态玻璃保留纤细折光边；纯黑无外框）
    let border_col = if skin.is_liquid_glass {
        Color32::from_rgba_unmultiplied(255, 255, 255, 195)
    } else if skin.is_borderless_black || skin.is_fluid_cloud {
        Color32::TRANSPARENT
    } else {
        skin.outer_border
    };
    if border_col.a() > 0 {
        let mut pts = Vec::with_capacity(EAR_SEGS * 2 + 24);
        // 左凹耳：从外顶到主体左侧
        let lc = Pos2::new(rect.left() - ear, rect.top() + ear);
        for i in 0..=EAR_SEGS {
            let a = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::FRAC_PI_2 * (i as f32 / EAR_SEGS as f32);
            pts.push(lc + Vec2::new(a.cos(), a.sin()) * ear);
        }
        // 左下圆角
        let blc = Pos2::new(rect.left() + br, rect.bottom() - br);
        for i in 0..=8 {
            let a = std::f32::consts::PI - std::f32::consts::FRAC_PI_2 * (i as f32 / 8.0);
            pts.push(blc + Vec2::new(a.cos(), a.sin()) * br);
        }
        // 右下圆角
        let brc = Pos2::new(rect.right() - br, rect.bottom() - br);
        for i in 0..=8 {
            let a = std::f32::consts::FRAC_PI_2 - std::f32::consts::FRAC_PI_2 * (i as f32 / 8.0);
            pts.push(brc + Vec2::new(a.cos(), a.sin()) * br);
        }
        // 右凹耳：从主体右侧到外顶
        let rc = Pos2::new(rect.right() + ear, rect.top() + ear);
        for i in 0..=EAR_SEGS {
            let a = std::f32::consts::PI
                + std::f32::consts::FRAC_PI_2 * (i as f32 / EAR_SEGS as f32);
            pts.push(rc + Vec2::new(a.cos(), a.sin()) * ear);
        }
        painter.add(egui::Shape::line(pts, Stroke::new(0.95_f32, border_col)));
    }
}
