use super::controls::{
    drawer_header, nest_action_tile_btn, nest_section_eyebrow, split_row_right_first,
};
use super::super::{LedgeAction, StageCommand};
use pawkit_pet::window_perch::{PerchPhase, WindowPerch};
use crate::care::WeatherPairSnapshot;
use crate::config::{Activity, DailyState, EdgeDock, PetDisplayMode, Settings, SittingAction};
use crate::ui::theme::{
    active_desktop_skin, active_drawer_scale, chip_button, ensure_contrast_over,
    paint_crisp_galley, pill_action_button, tfont, tfont_w, PawCushionStyle, Surface, TypeRole,
    Weight,
};
use chrono::{DateTime, Local};
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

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
    let display_mode = settings.pet_display_mode();
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    drawer_header(
        ui,
        "桌宠互动",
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
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                ui.is_enabled(),
                active,
                mode.label(),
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
                mode.label().to_string(),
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
                let label = match (on_window.is_some(), act) {
                    (true, Activity::GroundSleep) => "窗沿小睡",
                    (true, Activity::Stroll) => "沿窗散步",
                    _ => act.short_label(),
                };
                daily_items.push((label, selected(&cmd, current_act == act && active_sitting.is_none()), cmd));
            }
            for (label, cmd) in [
                ("舔爪洗脸", StageCommand::RequestGroom),
                ("伸个懒腰", StageCommand::TriggerCatStretchOnly),
            ] {
                daily_items.push((label, selected(&cmd, false), cmd));
            }
            daily_items.push(("睡醒散步", false, StageCommand::RequestWakeStrollShowcase));

            let sitting_items = SittingAction::INTERACTIVE_MENU.map(|action| {
                let cmd = StageCommand::RequestSittingAction(action);
                (action.short_label(), selected(&cmd, active_sitting == Some(action)), cmd)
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

            section(ui, "互动动作", &daily_items);
            ui.add_space(1.5 * s);
            section(ui, "端坐小动作", &sitting_items);
        }
        PetDisplayMode::Office => {
            let tile_h = 26.2 * s;
            let scale_pct = (settings.stage_scale * 100.0).round() as u32;
            let size_items = [
                ("小巧", scale_pct <= 85, StageCommand::SetStageScalePercent(80), false),
                (
                    "标准",
                    (86..=108).contains(&scale_pct),
                    StageCommand::SetStageScalePercent(100),
                    false,
                ),
                ("大只", scale_pct >= 109, StageCommand::SetStageScalePercent(115), false),
                (
                    "回日常",
                    false,
                    StageCommand::SetPetDisplayMode(PetDisplayMode::Daily),
                    false,
                ),
            ];
            let tile_w_4 = (full_w - 3.0 * gap) / 4.0;
            nest_section_eyebrow(ui, "桌宠体型", &skin, s);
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
                    "贴左侧",
                    settings.edge_dock == Some(EdgeDock::Left),
                    StageCommand::SetEdgeDock(Some(EdgeDock::Left)),
                ),
                (
                    "贴右侧",
                    settings.edge_dock == Some(EdgeDock::Right),
                    StageCommand::SetEdgeDock(Some(EdgeDock::Right)),
                ),
                (
                    "贴底部",
                    settings.edge_dock == Some(EdgeDock::Bottom),
                    StageCommand::SetEdgeDock(Some(EdgeDock::Bottom)),
                ),
            ];
            let tile_w_3 = (full_w - 2.0 * gap) / 3.0;
            nest_section_eyebrow(ui, "贴边位置", &skin, s);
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
                    "唤回桌面日常",
                    StageCommand::SetPetDisplayMode(PetDisplayMode::Daily),
                ),
                (
                    "切到办公陪打字",
                    StageCommand::SetPetDisplayMode(PetDisplayMode::Office),
                ),
            ];
            let tile_w_2 = (full_w - gap) / 2.0;
            nest_section_eyebrow(ui, "快速切换", &skin, s);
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
                    "桌宠休息中 · 百宝袋仍在陪伴".to_string(),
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
                "唤回桌面陪伴",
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
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let on_sapphire = ensure_contrast_over(skin.on_accent, skin.sapphire, 4.5);
    let paw_style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    drawer_header(
        ui,
        "猫碗与水杯 · 饮水与养宠管家",
        &paw_style,
        false,
        settings.paw_reduce_motion,
        StageCommand::OpenSettingsSection(crate::ui::settings_view::SettingsSection::PetCare),
        Some("管家设置"),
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
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!(
                                    "今日饮水 {}/{} 杯（{} ml）",
                                    daily.water_cups, settings.water_goal_cups, ml
                                ))
                                .font(f_w_main)
                                .color(skin.text_primary),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!(
                                    "每 {} 分钟温和提醒一次",
                                    settings.water_interval_mins
                                ))
                                .font(f_w_sub)
                                .color(skin.text_secondary),
                            )
                            .truncate(),
                        );
                    });
                },
                |ui| {
                    if pill_action_button(
                        ui,
                        &format!("+ 喝一杯 ({}ml)", settings.water_cup_ml),
                        skin.sapphire,
                        on_sapphire,
                    )
                    .clicked()
                    {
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
                .map(|w| format!("办公：{}", w.summary()))
                .unwrap_or_else(|| "办公天气加载中…".into());
            ui.label(
                egui::RichText::new(office_txt)
                    .font(f_wea)
                    .color(skin.text_primary),
            );
            if let Some(home) = &weather.home {
                ui.label(
                    egui::RichText::new(format!("· 家里：{}", home.summary()))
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
            let food_text = format!(
                "{}：约剩 {}g（够吃 {} 天）",
                settings.food.brand_note, rem_g, rem_days
            );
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
                    if chip_button(ui, "拆新粮重置", false).clicked() {
                        commands.push(StageCommand::ResetFoodBag);
                    }
                },
            );
        });

    ui.add_space(5.0 * s);
    let f_care_hdr = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
    ui.label(
        egui::RichText::new(format!("{} 的近期护理备忘：", settings.profile.name))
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
                    format!("已超期 {} 天", -rem)
                } else if rem == 0 {
                    "今天到期".into()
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
                        if chip_button(ui, "已做 ✓", false).clicked() {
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
