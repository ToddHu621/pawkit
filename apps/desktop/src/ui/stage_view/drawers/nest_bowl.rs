use super::controls::{
    drawer_header, nest_action_tile_btn, nest_section_eyebrow, split_row_right_first,
};
use super::super::{LedgeAction, StageCommand};
use pawkit_pet::window_perch::{PerchPhase, WindowPerch};
use crate::care::WeatherPairSnapshot;
use crate::config::{Activity, DailyState, EdgeDock, PetDisplayMode, Settings, SittingAction};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::theme::{
    active_desktop_skin, active_drawer_scale, chip_button, ensure_contrast_over,
    paint_crisp_galley, pill_action_button, tfont, tfont_w, PawCushionStyle, Surface, TypeRole,
    Weight,
};
use chrono::{DateTime, Local};
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

fn display_mode_label(mode: PetDisplayMode, loc: AppLocale) -> &'static str {
    match mode {
        PetDisplayMode::Daily => l_loc(loc, "日常", "Daily"),
        PetDisplayMode::Office => l_loc(loc, "办公", "Office"),
        PetDisplayMode::Docked => l_loc(loc, "贴边", "Dock"),
        PetDisplayMode::Hidden => l_loc(loc, "隐藏", "Hide"),
    }
}

fn activity_label(act: Activity, on_window: bool, loc: AppLocale) -> &'static str {
    match (on_window, act) {
        (true, Activity::GroundSleep) => l_loc(loc, "窗沿小睡", "Rail Nap"),
        (true, Activity::Stroll) => l_loc(loc, "沿窗散步", "Rail Walk"),
        (_, Activity::BedSleep) => l_loc(loc, "回窝睡", "Bed Nap"),
        (_, Activity::Eat) => l_loc(loc, "去吃饭", "Eat"),
        (_, Activity::Play) => l_loc(loc, "玩毛线球", "Play Yarn"),
        (_, Activity::Roll) => l_loc(loc, "打个滚", "Roll"),
        (_, Activity::Crouch) => l_loc(loc, "趴着陪我", "Loaf"),
        (_, Activity::GroundSleep) => l_loc(loc, "地上睡", "Floor Nap"),
        (_, Activity::FrontSit) => l_loc(loc, "正面端坐", "Sit"),
        (_, Activity::Stroll) => l_loc(loc, "慢慢散步", "Stroll"),
        (_, Activity::Drink) => l_loc(loc, "去喝水", "Drink"),
    }
}

fn sitting_action_label(action: SittingAction, loc: AppLocale) -> &'static str {
    match action {
        SittingAction::PetHead => l_loc(loc, "眯眼蹭蹭", "Nuzzle"),
        SittingAction::Blink => l_loc(loc, "慢眨眼", "Slow Blink"),
        SittingAction::HeadTilt => l_loc(loc, "歪头看看", "Head Tilt"),
        SittingAction::RaisePaw => l_loc(loc, "抬爪打招呼", "Wave Paw"),
    }
}

fn weather_cond_en(code: u32) -> &'static str {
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
pub(super) fn render_bed_drawer(
    ui: &mut egui::Ui,
    settings: &Settings,
    paw_style: &PawCushionStyle,
    current_act: Activity,
    active_sitting: Option<SittingAction>,
    perch: Option<&WindowPerch>,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) {
    let loc = active_locale(ui.ctx());
    let display_mode = settings.pet_display_mode();
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    drawer_header(
        ui,
        l_loc(loc, "桌宠互动", "Pet Actions"),
        paw_style,
        true,
        settings.paw_reduce_motion,
        StageCommand::OpenSettings(Some(0)),
        None,
        false,
        commands,
        close_drawer,
    );
    ui.spacing_mut().item_spacing.y = 4.5 * s;

    // 1. 顶部全局模式一体式凹槽悬浮胶囊滑轨（与下方动作磁贴彻底分层，零原生悬浮框）
    let full_w = ui.available_width();
    let track_pad = 2.5 * s;
    let mode_gap = 3.0 * s;
    let track_h = 28.5 * s;
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, track_h), Sense::hover());
    if ui.is_rect_visible(track_rect) {
        ui.painter()
            .rect_filled(track_rect, 9.5 * s, skin.segmented_well);
        ui.painter().rect_stroke(
            track_rect,
            9.5 * s,
            Stroke::new((0.95 * s).max(0.85), skin.stage_border),
            StrokeKind::Inside,
        );
    }
    let inner_track = track_rect.shrink(track_pad);
    let seg_w = ((inner_track.width() - 3.0 * mode_gap) / 4.0).max(24.0 * s);
    for (idx, mode) in PetDisplayMode::ALL.into_iter().enumerate() {
        let x0 = inner_track.left() + idx as f32 * (seg_w + mode_gap);
        let seg_r = Rect::from_min_size(
            Pos2::new(x0, inner_track.top()),
            Vec2::new(seg_w, inner_track.height()),
        );
        let resp = ui.interact(seg_r, ui.id().with(("nest_mode_seg", idx)), Sense::click());
        let active = display_mode == mode;
        let mode_lbl = display_mode_label(mode, loc);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                ui.is_enabled(),
                active,
                mode_lbl,
            )
        });
        if ui.is_rect_visible(seg_r) {
            let painter = ui.painter();
            if active {
                let active_border =
                    crate::ui::theme::mix_rgb(skin.selected_pill_border, skin.caramel, 0.35);
                painter.rect_filled(
                    seg_r.translate(Vec2::new(0.0, 0.9 * s)),
                    7.2 * s,
                    skin.selected_pill_shadow,
                );
                painter.rect_filled(seg_r, 7.2 * s, skin.selected_pill);
                painter.rect_stroke(
                    seg_r,
                    7.2 * s,
                    Stroke::new((1.05 * s).max(1.0), active_border),
                    StrokeKind::Inside,
                );
            } else if resp.hovered() {
                painter.rect_filled(seg_r, 7.2 * s, skin.hover_fill);
                painter.rect_stroke(
                    seg_r,
                    7.2 * s,
                    Stroke::new(
                        (0.8 * s).max(0.8),
                        Color32::from_rgba_unmultiplied(
                            skin.stage_border.r(),
                            skin.stage_border.g(),
                            skin.stage_border.b(),
                            150,
                        ),
                    ),
                    StrokeKind::Inside,
                );
            }
            let raw_ink = if active || resp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            };
            let bg_ref = if active {
                skin.selected_pill
            } else if resp.hovered() {
                skin.hover_fill
            } else {
                skin.segmented_well
            };
            let fg = ensure_contrast_over(raw_ink, bg_ref, 4.6);
            let g = painter.layout_no_wrap(
                mode_lbl.to_string(),
                tfont_w(
                    Surface::Stage,
                    TypeRole::Callout,
                    if active {
                        Weight::Medium
                    } else {
                        Weight::Regular
                    },
                    s,
                ),
                fg,
            );
            paint_crisp_galley(
                painter,
                seg_r.center() - g.mesh_bounds.center().to_vec2(),
                g,
                fg,
            );
        }
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !active {
            commands.push(StageCommand::SetPetDisplayMode(mode));
            *close_drawer = matches!(mode, PetDisplayMode::Hidden | PetDisplayMode::Docked);
        }
    }

    let gap = 5.5 * s;
    match display_mode {
        PetDisplayMode::Daily => {
            // 2. 互动动作 (3×4) 与 端坐小动作 (1×4) 高对比磨砂磁贴网格
            let on_window = perch.filter(|pet| pet.on_rail());
            let selected = |cmd: &StageCommand, ground: bool| {
                match (perch, cmd.ledge_action()) {
                    (None, _) => ground,
                    (Some(pet), Some(LedgeAction::Rest(action))) => pet.current_rest() == Some(action),
                    (Some(pet), Some(LedgeAction::Walk)) => pet.phase() == PerchPhase::StepIn,
                    _ => false,
                }
            };
            let first_actions = [
                Activity::Play,
                Activity::Roll,
                Activity::Stroll,
                Activity::Drink,
            ];
            let mut daily_items: Vec<(&'static str, bool, StageCommand)> = Vec::with_capacity(12);
            let other_actions = Activity::ALL
                .into_iter()
                .filter(|act| !first_actions.contains(act));
            for act in first_actions.into_iter().chain(other_actions) {
                let cmd = StageCommand::RequestActivity(act);
                let label = activity_label(act, on_window.is_some(), loc);
                daily_items.push((label, selected(&cmd, current_act == act && active_sitting.is_none()), cmd));
            }
            for (label, cmd) in [
                (l_loc(loc, "舔爪洗脸", "Groom"), StageCommand::RequestGroom),
                (
                    l_loc(loc, "伸个懒腰", "Stretch"),
                    StageCommand::TriggerCatStretchOnly,
                ),
            ] {
                daily_items.push((label, selected(&cmd, false), cmd));
            }
            daily_items.push((
                l_loc(loc, "睡醒散步", "Wake Walk"),
                false,
                StageCommand::RequestWakeStrollShowcase,
            ));

            let sitting_items = SittingAction::INTERACTIVE_MENU.map(|action| {
                let cmd = StageCommand::RequestSittingAction(action);
                (
                    sitting_action_label(action, loc),
                    selected(&cmd, active_sitting == Some(action)),
                    cmd,
                )
            });

            let tile_width = (full_w - 3.0 * gap) / 4.0;
            let tile_size = Vec2::new(tile_width, 26.2 * s);
            let mut section = |ui: &mut egui::Ui, title: &str, items: &[(&str, bool, StageCommand)]| {
                nest_section_eyebrow(ui, title, &skin, s);
                for row in items.chunks(4) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (label, selected, command) in row {
                            if nest_action_tile_btn(ui, label, *selected, tile_size, &skin, s).clicked() {
                                commands.push(command.clone());
                                *close_drawer = true;
                            }
                        }
                    });
                }
            };

            section(ui, l_loc(loc, "互动动作", "Activities"), &daily_items);
            ui.add_space(1.5 * s);
            section(ui, l_loc(loc, "端坐小动作", "Sitting Emotes"), &sitting_items);
        }
        PetDisplayMode::Office => {
            let tile_h = 26.2 * s;
            let scale_pct = (settings.stage_scale * 100.0).round() as u32;
            let size_items = [
                (
                    l_loc(loc, "小巧", "Small"),
                    scale_pct <= 85,
                    StageCommand::SetStageScalePercent(80),
                    false,
                ),
                (
                    l_loc(loc, "标准", "Normal"),
                    (86..=108).contains(&scale_pct),
                    StageCommand::SetStageScalePercent(100),
                    false,
                ),
                (
                    l_loc(loc, "大只", "Large"),
                    scale_pct >= 109,
                    StageCommand::SetStageScalePercent(115),
                    false,
                ),
                (
                    l_loc(loc, "回日常", "Daily"),
                    false,
                    StageCommand::SetPetDisplayMode(PetDisplayMode::Daily),
                    false,
                ),
            ];
            let tile_w_4 = (full_w - 3.0 * gap) / 4.0;
            nest_section_eyebrow(ui, l_loc(loc, "桌宠体型", "Pet Size"), &skin, s);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (label, selected, command, should_close) in size_items {
                    if nest_action_tile_btn(ui, label, selected, Vec2::new(tile_w_4, tile_h), &skin, s)
                        .clicked()
                    {
                        commands.push(command);
                        if should_close {
                            *close_drawer = true;
                        }
                    }
                }
            });
        }
        PetDisplayMode::Docked => {
            ui.spacing_mut().item_spacing.y = 3.2 * s;
            let tile_h = 24.0 * s;
            let dock_items = [
                (
                    l_loc(loc, "贴左侧", "Left"),
                    settings.edge_dock == Some(EdgeDock::Left),
                    StageCommand::SetEdgeDock(Some(EdgeDock::Left)),
                ),
                (
                    l_loc(loc, "贴右侧", "Right"),
                    settings.edge_dock == Some(EdgeDock::Right),
                    StageCommand::SetEdgeDock(Some(EdgeDock::Right)),
                ),
                (
                    l_loc(loc, "贴底部", "Bottom"),
                    settings.edge_dock == Some(EdgeDock::Bottom),
                    StageCommand::SetEdgeDock(Some(EdgeDock::Bottom)),
                ),
            ];
            let tile_w_3 = (full_w - 2.0 * gap) / 3.0;
            nest_section_eyebrow(ui, l_loc(loc, "贴边位置", "Dock Edge"), &skin, s);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (label, selected, command) in dock_items {
                    if nest_action_tile_btn(ui, label, selected, Vec2::new(tile_w_3, tile_h), &skin, s)
                        .clicked()
                    {
                        commands.push(command);
                        *close_drawer = true;
                    }
                }
            });

            let switch_items = [
                (
                    l_loc(loc, "唤回桌面日常", "Back to Daily"),
                    StageCommand::SetPetDisplayMode(PetDisplayMode::Daily),
                ),
                (
                    l_loc(loc, "切到办公陪打字", "Office Mode"),
                    StageCommand::SetPetDisplayMode(PetDisplayMode::Office),
                ),
            ];
            let tile_w_2 = (full_w - gap) / 2.0;
            nest_section_eyebrow(ui, l_loc(loc, "快速切换", "Quick Switch"), &skin, s);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (label, command) in switch_items {
                    if nest_action_tile_btn(ui, label, false, Vec2::new(tile_w_2, tile_h), &skin, s)
                        .clicked()
                    {
                        commands.push(command);
                        *close_drawer = true;
                    }
                }
            });
        }
        PetDisplayMode::Hidden => {
            let (cap_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, 18.0 * s), Sense::hover());
            if ui.is_rect_visible(cap_rect) {
                let caption = ui.painter().layout_no_wrap(
                    l_loc(
                        loc,
                        "桌宠休息中 · 百宝袋仍在陪伴",
                        "Pet is resting · Paw Bag stays active",
                    )
                    .to_string(),
                    tfont(Surface::Stage, TypeRole::Footnote, s),
                    skin.text_secondary,
                );
                paint_crisp_galley(
                    ui.painter(),
                    cap_rect.center() - caption.mesh_bounds.center().to_vec2(),
                    caption,
                    skin.text_secondary,
                );
            }
            if nest_action_tile_btn(
                ui,
                l_loc(loc, "唤回桌面陪伴", "Bring Pet Back"),
                true,
                Vec2::new(full_w, 28.0 * s),
                &skin,
                s,
            )
            .clicked()
            {
                commands.push(StageCommand::SetPetDisplayMode(PetDisplayMode::Daily));
                *close_drawer = true;
            }
        }
    }
}

pub(super) fn render_bowl_drawer(
    ui: &mut egui::Ui,
    now: DateTime<Local>,
    settings: &Settings,
    daily: &DailyState,
    weather: &WeatherPairSnapshot,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) {
    let loc = active_locale(ui.ctx());
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let on_sapphire = ensure_contrast_over(skin.on_accent, skin.sapphire, 4.5);
    let paw_style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    drawer_header(
        ui,
        l_loc(loc, "猫碗与水杯 · 饮水与养宠管家", "Bowl & Cup · Water & Pet Care"),
        &paw_style,
        false,
        settings.paw_reduce_motion,
        StageCommand::OpenSettingsSection(crate::ui::settings_view::SettingsSection::PetCare),
        Some(l_loc(loc, "管家设置", "Care Settings")),
        true,
        commands,
        close_drawer,
    );

    // 1. 饮水打卡区
    egui::Frame::NONE
        .fill(skin.sapphire_soft)
        .stroke(Stroke::new(
            0.8 * s,
            Color32::from_rgba_unmultiplied(
                skin.sapphire.r(),
                skin.sapphire.g(),
                skin.sapphire.b(),
                74,
            ),
        ))
        .corner_radius(11.0 * s)
        .inner_margin(egui::Margin::symmetric(
            (10.0 * s).round() as i8,
            (8.0 * s).round() as i8,
        ))
        .show(ui, |ui| {
            let f_w_main = tfont(Surface::Stage, TypeRole::Headline, s);
            let f_w_sub = tfont(Surface::Stage, TypeRole::Footnote, s);
            let ml = daily.water_cups * settings.water_cup_ml;
            split_row_right_first(
                ui,
                36.0 * s,
                |ui| {
                    ui.vertical(|ui| {
                        let water_main = if loc.is_english() {
                            format!(
                                "Water {}/{} cups ({} ml)",
                                daily.water_cups, settings.water_goal_cups, ml
                            )
                        } else {
                            format!(
                                "今日饮水 {}/{} 杯（{} ml）",
                                daily.water_cups, settings.water_goal_cups, ml
                            )
                        };
                        let water_sub = if loc.is_english() {
                            format!("Gentle reminder every {}m", settings.water_interval_mins)
                        } else {
                            format!("每 {} 分钟温和提醒一次", settings.water_interval_mins)
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(water_main)
                                    .font(f_w_main)
                                    .color(skin.text_primary),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(water_sub)
                                    .font(f_w_sub)
                                    .color(skin.text_secondary),
                            )
                            .truncate(),
                        );
                    });
                },
                |ui| {
                    let cup_btn = if loc.is_english() {
                        format!("+1 Cup ({}ml)", settings.water_cup_ml)
                    } else {
                        format!("+ 喝一杯 ({}ml)", settings.water_cup_ml)
                    };
                    if pill_action_button(ui, &cup_btn, skin.sapphire, on_sapphire).clicked() {
                        commands.push(StageCommand::DrinkWater);
                        *close_drawer = true;
                    }
                },
            );
        });

    ui.add_space(6.0 * s);

    // 2. 双城天气守望（公司 + 家里进宝所在城市）
    if settings.weather_enabled {
        let f_wea = tfont(Surface::Stage, TypeRole::Callout, s);
        let f_wea_home = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
        ui.horizontal_wrapped(|ui| {
            let office_txt = weather
                .office
                .as_ref()
                .map(|w| {
                    if loc.is_english() {
                        format!(
                            "Work: {} {:.0}° {}",
                            w.city,
                            w.temp_c,
                            weather_cond_en(w.wmo_code)
                        )
                    } else {
                        format!("办公：{}", w.summary())
                    }
                })
                .unwrap_or_else(|| l_loc(loc, "办公天气加载中…", "Loading work weather…").into());
            ui.label(
                egui::RichText::new(office_txt)
                    .font(f_wea)
                    .color(skin.text_primary),
            );
            if let Some(home) = &weather.home {
                let home_txt = if loc.is_english() {
                    format!(
                        "· Home: {} {:.0}° {}",
                        home.city,
                        home.temp_c,
                        weather_cond_en(home.wmo_code)
                    )
                } else {
                    format!("· 家里：{}", home.summary())
                };
                ui.label(
                    egui::RichText::new(home_txt)
                        .font(f_wea_home)
                        .color(skin.caramel),
                );
            }
        });
        ui.add_space(4.0 * s);
    }

    // 3. 铲屎官周期护理与口粮余量
    let today = now.date_naive();
    let (rem_g, rem_days) = settings.food.remaining_grams_and_days(today);
    let food_low = settings.food.needs_restock(today);

    egui::Frame::NONE
        .fill(if food_low {
            skin.coral_soft
        } else {
            skin.stage_card
        })
        .stroke(Stroke::new(
            0.8 * s,
            if food_low {
                Color32::from_rgba_unmultiplied(skin.coral.r(), skin.coral.g(), skin.coral.b(), 86)
            } else {
                skin.stage_border
            },
        ))
        .corner_radius(11.0 * s)
        .inner_margin(egui::Margin::symmetric(
            (10.0 * s).round() as i8,
            (7.0 * s).round() as i8,
        ))
        .show(ui, |ui| {
            let f_food = tfont_w(Surface::Stage, TypeRole::Body, Weight::Medium, s);
            let food_text = if loc.is_english() {
                format!(
                    "{}: ~{}g left ({}d)",
                    settings.food.brand_note, rem_g, rem_days
                )
            } else {
                format!(
                    "{}：约剩 {}g（够吃 {} 天）",
                    settings.food.brand_note, rem_g, rem_days
                )
            };
            split_row_right_first(
                ui,
                25.0 * s,
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&food_text)
                                .font(f_food)
                                .color(if food_low {
                                    skin.coral
                                } else {
                                    skin.text_primary
                                }),
                        )
                        .truncate(),
                    );
                },
                |ui| {
                    if chip_button(ui, l_loc(loc, "拆新粮重置", "New Bag"), false).clicked() {
                        commands.push(StageCommand::ResetFoodBag);
                    }
                },
            );
        });

    ui.add_space(5.0 * s);
    let f_care_hdr = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
    let care_hdr_txt = if loc.is_english() {
        format!("{}'s Upcoming Care:", settings.profile.name)
    } else {
        format!("{} 的近期护理备忘：", settings.profile.name)
    };
    ui.label(
        egui::RichText::new(care_hdr_txt)
            .font(f_care_hdr)
            .color(skin.text_secondary),
    );
    ui.add_space(2.0 * s);

    egui::ScrollArea::vertical()
        .id_salt("bowl_care_scroll")
        .max_height(114.0 * s)
        .show(ui, |ui| {
            let f_task = tfont(Surface::Stage, TypeRole::Body, s);
            let f_tag = tfont(Surface::Stage, TypeRole::Caption, s);
            let mut sorted: Vec<_> = settings.care_tasks.iter().filter(|t| t.enabled).collect();
            sorted.sort_by_key(|t| t.days_remaining(today));
            for task in sorted.into_iter().take(4) {
                let rem = task.days_remaining(today);
                let due = rem <= 2;
                let tag = if rem < 0 {
                    if loc.is_english() {
                        format!("{}d overdue", -rem)
                    } else {
                        format!("已超期 {} 天", -rem)
                    }
                } else if rem == 0 {
                    l_loc(loc, "今天到期", "Due today").into()
                } else if loc.is_english() {
                    format!("{rem}d left")
                } else {
                    format!("余 {} 天", rem)
                };
                split_row_right_first(
                    ui,
                    25.0 * s,
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&task.title)
                                    .font(f_task.clone())
                                    .color(skin.text_primary),
                            )
                            .truncate(),
                        );
                    },
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0 * s;
                        if chip_button(ui, l_loc(loc, "已做 ✓", "Done ✓"), false).clicked() {
                            commands.push(StageCommand::MarkCareDone(task.id.clone()));
                        }
                        ui.label(
                            egui::RichText::new(format!("({tag})"))
                                .font(f_tag.clone())
                                .color(if due {
                                    skin.coral
                                } else {
                                    skin.text_secondary
                                }),
                        );
                    },
                );
            }
        });
}
