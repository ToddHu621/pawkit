//! Adds running desktop apps to the top capsule's avoidance rules.

use super::{card_divider, setting_control_row, setting_switch_row, settings_card};
use crate::config::Settings;
use crate::shell::env_sense::{
    avoidance_exe_name, is_avoidance_browser, same_avoidance_app, AvoidanceApp,
};
use crate::shell::resources::AVOIDANCE_APP_SCAN;
use crate::ui::theme::{
    paint_search_icon, settings_primary_button, settings_scoped_style, sfont, status_pill,
    themed_chip_button, SettingsPalette, TypeRole,
};
use eframe::egui::{self, Sense, Stroke, Vec2};
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default)]
pub(super) struct AvoidancePicker {
    open: bool,
    pending: Option<Receiver<Vec<AvoidanceApp>>>,
    apps: Vec<AvoidanceApp>,
    query: String,
}

impl AvoidancePicker {
    fn refresh(&mut self, ctx: &egui::Context) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let viewport = ctx.viewport_id();
        if AVOIDANCE_APP_SCAN
            .spawn(move || {
                let _ = tx.send(crate::shell::env_sense::running_avoidance_apps());
                ctx.request_repaint_of(viewport);
            })
            .is_some()
        {
            self.pending = Some(rx);
        }
    }

    #[allow(dead_code)]
    pub(super) fn render(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
    ) -> bool {
        let mut changed = false;
        settings_card(ui, pal, "遮挡时收起", None, |ui| {
            changed |= setting_switch_row(
                ui, "paw-top-auto-avoid", "百宝袋被挡住时缩成细条", "固定在顶部时生效，鼠标靠近可展开",
                &mut settings.paw_top_auto_avoid, pal,
            );
            ui.add_enabled_ui(settings.paw_top_auto_avoid, |ui| {
                changed |= self.render_inline_body_inner(ui, pal, settings);
            });
        });
        changed | self.show_picker(ui.ctx(), pal, settings)
    }

    /// 供设置 v3「被窗口挡住时」展开行直接内嵌使用（无外层卡片、不重复总开关，保留弹窗选应用）。
    pub(super) fn render_inline_body(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
    ) -> bool {
        let changed = self.render_inline_body_inner(ui, pal, settings);
        changed | self.show_picker(ui.ctx(), pal, settings)
    }

    fn render_inline_body_inner(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
    ) -> bool {
        let mut changed = false;
        changed |= setting_switch_row(
            ui,
            "paw-avoid-browsers",
            "常用浏览器",
            "识别 Chrome、Edge、夸克等浏览器",
            &mut settings.paw_top_avoid_browsers,
            pal,
        );
        changed |= setting_switch_row(
            ui,
            "paw-avoid-full-hide",
            "避让时完全隐藏（关闭则缩成细指示条）",
            "默认缩为极细 4pt 指示条（播歌时化作极简进度线）；开启后完全隐藏，鼠标贴顶即唤回",
            &mut settings.paw_avoid_full_hide,
            pal,
        );
        card_divider(ui, pal);
        changed |= setting_switch_row(
            ui,
            "paw-click-through-mode",
            "游戏 / 绘图防误触穿透模式",
            "收起态完全不响应鼠标悬停与点击（穿透到底层窗口），仅保留视觉展示，可通过快捷键或托盘展开",
            &mut settings.paw_click_through_mode,
            pal,
        );
        changed |= setting_switch_row(
            ui,
            "paw-hotkey-enabled",
            "全局快捷键唤起百宝袋（Ctrl+Alt+P）",
            "按快捷键展开后支持 ←/→ 切页与 Esc 关闭，关闭时自动将键盘焦点归还原窗口",
            &mut settings.paw_hotkey_enabled,
            pal,
        );
        card_divider(ui, pal);
        setting_control_row(ui, "指定应用", "打开这些应用时也可自动收起百宝袋", pal, |ui| {
            if themed_chip_button(ui, "添加应用", false, pal).clicked() {
                self.open = true;
                self.query.clear();
                self.refresh(ui.ctx());
            }
        });
        let mut remove = None;
        for (index, path) in settings.paw_top_avoid_apps.iter().enumerate() {
            let exe = avoidance_exe_name(path);
            let name = exe
                .rsplit_once('.')
                .filter(|(_, ext)| ext.eq_ignore_ascii_case("exe"))
                .map_or(exe, |(name, _)| name);
            egui::Frame::NONE
                .fill(pal.subtle_bg)
                .corner_radius(9.0)
                .stroke(Stroke::new(0.8_f32, pal.row_divider))
                .inner_margin(egui::Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let info_w = (ui.available_width() - 68.0).max(60.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(info_w);
                            ui.spacing_mut().item_spacing.y = 1.5;
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(name)
                                        .font(sfont(TypeRole::Headline))
                                        .color(pal.text),
                                )
                                .truncate(),
                            );
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(path)
                                        .font(sfont(TypeRole::Code))
                                        .color(pal.muted),
                                )
                                .truncate(),
                            );
                        });
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if themed_chip_button(ui, "移除", false, pal).clicked() {
                                    remove = Some(index);
                                }
                            },
                        );
                    });
                });
        }
        if let Some(index) = remove {
            settings.paw_top_avoid_apps.remove(index);
            changed = true;
        }
        changed
    }

    fn show_picker(
        &mut self,
        ctx: &egui::Context,
        pal: &SettingsPalette,
        settings: &mut Settings,
    ) -> bool {
        if !self.open || !settings.paw_top_auto_avoid {
            self.open = false;
            return false;
        }
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(apps) => {
                    self.apps = apps;
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let width = (ctx.screen_rect().width() - 64.0).clamp(260.0, 420.0);
        let height = (ctx.screen_rect().height() - 240.0).clamp(110.0, 260.0);
        let mut selected = None;
        let mut close = false;
        let scoped_style = settings_scoped_style(ctx.style().as_ref(), pal);
        let modal = egui::Modal::new(egui::Id::new("paw-avoid-app-picker"))
            .frame(egui::Frame::popup(&scoped_style));
        let modal = modal.show(ctx, |ui| {
            ui.set_style(scoped_style);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 10.0;

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("添加避让应用")
                        .font(sfont(TypeRole::Title2))
                        .color(pal.text),
                );
                if self.pending.is_some() {
                    ui.spinner();
                }
            });

            egui::Frame::NONE
                .fill(pal.input_bg)
                .corner_radius(8.5)
                .stroke(Stroke::new(0.95_f32, pal.input_border))
                .inner_margin(egui::Margin::symmetric(9, 5))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (ic, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        paint_search_icon(ui.painter(), ic.center(), pal.muted);
                        let has_query = !self.query.is_empty();
                        let reserve = if has_query { 52.0 } else { 0.0 };
                        let search = ui.add_sized(
                            [(ui.available_width() - reserve).max(0.0), 22.0],
                            egui::TextEdit::singleline(&mut self.query)
                                .font(sfont(TypeRole::Callout))
                                .frame(false)
                                .hint_text("搜索应用或窗口标题…"),
                        );
                        if has_query && themed_chip_button(ui, "清除", false, pal).clicked() {
                            self.query.clear();
                            search.request_focus();
                        }
                    });
                });

            let query = self.query.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_height(height);
                    ui.spacing_mut().item_spacing.y = 5.0;
                    let mut found = false;
                    for app in &self.apps {
                        let exe = avoidance_exe_name(&app.path);
                        if !exe.to_lowercase().contains(&query)
                            && !app.title.to_lowercase().contains(&query)
                        {
                            continue;
                        }
                        found = true;
                        let covered = settings.paw_top_avoid_browsers && is_avoidance_browser(exe);
                        let added = settings
                            .paw_top_avoid_apps
                            .iter()
                            .any(|path| same_avoidance_app(path, &app.path));
                        egui::Frame::NONE
                            .fill(pal.subtle_bg)
                            .corner_radius(8.5)
                            .stroke(Stroke::new(0.8_f32, pal.row_divider))
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let label_w = (ui.available_width() - 78.0).max(48.0);
                                    ui.vertical(|ui| {
                                        ui.set_max_width(label_w);
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(exe)
                                                    .font(sfont(TypeRole::Headline))
                                                    .color(pal.text),
                                            )
                                            .truncate(),
                                        );
                                        let sub = if app.title.trim().is_empty() {
                                            app.path.as_str()
                                        } else {
                                            app.title.as_str()
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(sub)
                                                    .font(sfont(TypeRole::Footnote))
                                                    .color(pal.muted),
                                            )
                                            .truncate(),
                                        );
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if covered {
                                                status_pill(
                                                    ui,
                                                    "已覆盖",
                                                    pal.muted,
                                                    pal.control_bg,
                                                );
                                            } else if added {
                                                status_pill(
                                                    ui,
                                                    "已添加",
                                                    pal.sage,
                                                    pal.sage_soft,
                                                );
                                            } else if themed_chip_button(ui, "添加", false, pal)
                                                .clicked()
                                            {
                                                selected = Some(app.path.clone());
                                            }
                                        },
                                    );
                                });
                            });
                    }
                    if !found {
                        let message = if self.pending.is_some() {
                            "正在查找运行中的应用…"
                        } else {
                            "未找到匹配应用，打开目标软件后点击「刷新列表」。"
                        };
                        ui.label(
                            egui::RichText::new(message)
                                .font(sfont(TypeRole::Footnote))
                                .color(pal.muted),
                        );
                    }
                });

            ui.horizontal(|ui| {
                ui.add_enabled_ui(self.pending.is_none(), |ui| {
                    if themed_chip_button(ui, "刷新列表", false, pal).clicked() {
                        self.refresh(ctx);
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = settings_primary_button(ui, "完成", None, pal).clicked();
                });
            });
        });
        self.open = !close && !modal.should_close();
        if let Some(path) = selected {
            settings.paw_top_avoid_apps.push(path);
            return true;
        }
        false
    }
}
