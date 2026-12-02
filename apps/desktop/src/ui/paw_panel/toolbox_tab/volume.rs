//! 子工具 ①：应用音量混音（主设备总音量条 + 仅展示正在播放声音的应用的舒展独立滑条行）。

use super::super::assistant_tabs::{fit_single_line_galley, mix_tint};
use super::super::*;
use super::icons::{
    paint_headphone_glyph, paint_speaker_glyph, paint_system_sound_icon, paint_volume_app_icon,
};
use super::ios_ui::{
    ios_group_fill, ios_well_fill, paint_ios_group_card, paint_ios_inset_divider, IOS_BLUE,
    IOS_GREEN, IOS_ORANGE, IOS_RED,
};
use super::registry::{HeaderRightAction, LauncherBadge, ToolboxToolModule};
use super::volume_rules::render_toolbox_volume_settings;
use super::ToolboxUiState;
use crate::assist::audio_mixer::{
    format_volume_readout, scalar_to_slider, slider_to_scalar, AppIconRgba, AudioAppSession,
    AudioDeviceSnapshot, AudioMixerCommand, VolumeAdjustSource, VolumeMixerConfig,
    VolumeStepAlgorithm,
};
use crate::assist::toolbox_data::ToolboxTool;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};
use std::collections::HashMap;

const MAX_APP_ICON_TEXTURES: usize = 64;

pub(super) struct VolumeTool;

impl ToolboxToolModule for VolumeTool {
    fn tool(&self) -> ToolboxTool {
        ToolboxTool::Volume
    }

    fn header_title(&self, state: &ToolboxUiState) -> &'static str {
        if state.volume_settings_open {
            "调音规则"
        } else {
            "应用音量"
        }
    }

    fn header_right_action(&self, state: &ToolboxUiState) -> HeaderRightAction {
        let open = state.volume_settings_open;
        HeaderRightAction::Pill {
            id: "hdr_tb_volume_rules",
            label: if open { "完成" } else { "规则" },
            min_label: Some("规则"),
            selected: open,
        }
    }

    fn on_header_right_click(&self, state: &mut ToolboxUiState) {
        state.volume_settings_open = !state.volume_settings_open;
    }

    fn has_active_submode(&self, state: &ToolboxUiState) -> bool {
        state.volume_settings_open
    }

    fn step_back(&self, state: &mut ToolboxUiState) -> bool {
        if state.volume_settings_open {
            state.volume_settings_open = false;
            true
        } else {
            false
        }
    }

    fn on_leave(&self, state: &mut ToolboxUiState) {
        state.volume_settings_open = false;
    }

    fn launcher_badge(&self, _state: &ToolboxUiState, settings: &Settings) -> LauncherBadge {
        if settings.toolbox.volume.has_any_active_ceiling() {
            LauncherBadge::Dot(IOS_ORANGE)
        } else {
            LauncherBadge::None
        }
    }

    fn paint_app_icon(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        skin: &DesktopSkinPalette,
        hovered: bool,
        dimmed: bool,
        s: f32,
    ) {
        paint_volume_app_icon(painter, rect, skin, hovered, dimmed, s);
    }

    fn render_body(
        &self,
        state: &mut ToolboxUiState,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        accent: Color32,
        skin: &DesktopSkinPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) -> bool {
        if state.volume_settings_open {
            render_toolbox_volume_settings(state, ui, body, accent, skin, s, out);
        } else {
            render_toolbox_volume_mixer(state, ui, body, accent, skin, s, out);
        }
        false
    }
}

/// 在 egui 帧上下文中按 `app_key` 缓存进程 32×32 RGBA 图标纹理（有界缓存防 GPU 纹理泄漏）。
/// 先只读查缓存，未命中时在锁外调用 `ctx.load_texture` 上传纹理，最后单独写回缓存，
/// 避免在 `ctx.data_mut` 持有 `egui::Context` 写锁期间重入导致死锁。
pub(super) fn resolve_app_icon_texture(
    ctx: &egui::Context,
    app_key: &str,
    icon: &AppIconRgba,
) -> Option<egui::TextureId> {
    let expected_len = (icon.width as usize)
        .checked_mul(icon.height as usize)
        .and_then(|n| n.checked_mul(4))?;
    if icon.width == 0 || icon.height == 0 || icon.rgba.len() != expected_len {
        return None;
    }

    let cache_id = egui::Id::new("peeko_audio_app_icon_textures_v1");
    if let Some(id) = ctx.data(|d| {
        d.get_temp::<HashMap<String, TextureHandle>>(cache_id)
            .and_then(|c| c.get(app_key).map(TextureHandle::id))
    }) {
        return Some(id);
    }

    let img = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    let handle = ctx.load_texture(
        format!("peeko-app-icon-{app_key}"),
        img,
        TextureOptions::LINEAR,
    );
    let id = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<HashMap<String, TextureHandle>>(cache_id);
        if cache.len() >= MAX_APP_ICON_TEXTURES {
            cache.clear();
        }
        let id = handle.id();
        cache.insert(app_key.to_string(), handle);
        id
    });
    Some(id)
}

/// 主音量条与应用音量行共享的严格垂直对齐列宽几何：
/// 顶部主设备条与下方应用列表卡共同预留相同的 `right_gutter`，确保无论是否出现滚动条，
/// 所有滑条左端（0%）与右端（100%）始终严丝合缝落在完全相同的垂直像素列上。
#[derive(Clone, Copy, Debug)]
struct AudioRowLayout {
    pad_x: f32,
    icon_sz: f32,
    col_gap: f32,
    name_w: f32,
    slider_w: f32,
    readout_w: f32,
    mute_w: f32,
    right_gutter: f32,
}

impl AudioRowLayout {
    fn compute(total_w: f32, algo: VolumeStepAlgorithm, s: f32) -> Self {
        let pad_x = 8.0 * s;
        let right_gutter = 5.0 * s;
        let content_w = (total_w - pad_x * 2.0 - right_gutter).max(160.0 * s);
        let icon_sz = 16.5 * s;
        let col_gap = 6.0 * s;
        let readout_w = if algo == VolumeStepAlgorithm::Percentage {
            34.0 * s
        } else {
            46.0 * s
        };
        let mute_w = 18.0 * s;
        let name_w = (content_w * 0.23).clamp(64.0 * s, 90.0 * s);
        let slider_w =
            (content_w - icon_sz - name_w - readout_w - mute_w - col_gap * 4.0).max(80.0 * s);
        Self {
            pad_x,
            icon_sz,
            col_gap,
            name_w,
            slider_w,
            readout_w,
            mute_w,
            right_gutter,
        }
    }
}

/// 精简细轨 iOS 音量滑条（细轨 + 蓝填充 + 常显白环蓝圆钮 + 实时音频峰表微光 + 可选天花板上限刻度）：
/// - 支持鼠标点按/拖拽（返回 `Some(new_pos)`）与悬停滚轮步进（`allow_wheel == true` 时返回 `wheel_dir`）。
#[allow(clippy::too_many_arguments)]
fn paint_bolume_slider(
    ui: &mut egui::Ui,
    id: egui::Id,
    width: f32,
    row_h: f32,
    track_h: f32,
    slider_pos: f32,
    peak: f32,
    muted: bool,
    ceiling_pos: Option<f32>,
    allow_wheel: bool,
    _accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> (Option<f32>, i32) {
    let hit_h = (track_h + 10.0 * s).clamp(14.0 * s, row_h.max(14.0 * s));
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(width.max(48.0 * s), hit_h), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), track_h));
    let r = track_h * 0.5;

    let mut dragged_pos = None;
    if (resp.dragged() || resp.clicked()) && track.width() > 1.0 {
        if let Some(pt) = resp.interact_pointer_pos() {
            let mut p = ((pt.x - track.left()) / track.width()).clamp(0.0, 1.0);
            if let Some(cap) = ceiling_pos {
                p = p.min(cap.clamp(0.0, 1.0));
            }
            dragged_pos = Some(p);
        }
    }

    let mut wheel_dir = 0;
    if allow_wheel && ui.rect_contains_pointer(rect) {
        super::super::mark_panel_wheel_owned(ui.ctx());
        let wy = ui.input(|i| i.raw_scroll_delta.y);
        if wy.abs() >= 10.0 {
            wheel_dir = if wy > 0.0 { 1 } else { -1 };
            ui.ctx().input_mut(|i| {
                i.raw_scroll_delta = Vec2::ZERO;
                i.smooth_scroll_delta = Vec2::ZERO;
            });
        }
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let draw_pos = dragged_pos.unwrap_or(slider_pos).clamp(0.0, 1.0);
        let track_col = if skin.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 26)
        } else {
            Color32::from_rgba_unmultiplied(15, 23, 42, 22)
        };
        painter.rect_filled(track, r, track_col);

        // 天花板保护禁区微橙提示 + 细刻度线
        if let Some(cap) = ceiling_pos.filter(|&c| c < 0.995) {
            let cap_x = track.left() + track.width() * cap.clamp(0.0, 1.0);
            let forbidden = Rect::from_min_max(Pos2::new(cap_x, track.top()), track.max);
            let warn_col = ensure_contrast_over(IOS_ORANGE, skin.surface, 3.0);
            painter.rect_filled(
                forbidden,
                r,
                Color32::from_rgba_unmultiplied(warn_col.r(), warn_col.g(), warn_col.b(), 36),
            );
            painter.line_segment(
                [
                    Pos2::new(cap_x, track.top() - 2.0 * s),
                    Pos2::new(cap_x, track.bottom() + 2.0 * s),
                ],
                Stroke::new(1.4 * s, warn_col),
            );
        }

        let fill_col = if muted {
            if skin.is_dark {
                Color32::from_rgb(104, 110, 122)
            } else {
                Color32::from_rgb(174, 180, 190)
            }
        } else if resp.hovered() || resp.dragged() {
            if skin.is_dark {
                Color32::from_rgb(0x60, 0xA5, 0xFA)
            } else {
                Color32::from_rgb(0x0E, 0x67, 0xEB)
            }
        } else if skin.is_dark {
            Color32::from_rgb(0x3B, 0x82, 0xF6)
        } else {
            IOS_BLUE
        };

        let fill_w = (track.width() * draw_pos).clamp(0.0, track.width());
        if fill_w > 0.6 {
            let fill_rect = Rect::from_min_size(
                track.min,
                Vec2::new(fill_w.max(track_h).min(track.width()), track_h),
            );
            painter.rect_filled(fill_rect, r, fill_col);

            let p_level = if muted { 0.0 } else { peak.clamp(0.0, 1.0) };
            let meter_w = (fill_w * p_level).clamp(0.0, fill_w);
            if meter_w > 1.4 {
                let meter_h = (track_h * 0.52).max(1.8 * s);
                let meter_rect = Rect::from_min_size(
                    Pos2::new(track.left() + 0.8 * s, track.center().y - meter_h * 0.5),
                    Vec2::new((meter_w - 1.2 * s).max(meter_h), meter_h),
                );
                let meter_col = Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    if skin.is_dark { 175 } else { 150 },
                );
                painter.rect_filled(meter_rect, meter_h * 0.5, meter_col);
            }
        }

        let knob_r = if resp.hovered() || resp.dragged() {
            5.0 * s
        } else {
            4.6 * s
        };
        let knob_x =
            (track.left() + fill_w).clamp(track.left() + 3.0 * s, track.right() - 3.0 * s);
        let kc = Pos2::new(knob_x, track.center().y);
        painter.circle_filled(
            Pos2::new(kc.x, kc.y + 0.7 * s),
            knob_r + 0.45 * s,
            Color32::from_black_alpha(if skin.is_dark { 62 } else { 30 }),
        );
        painter.circle_filled(kc, knob_r, Color32::WHITE);
        painter.circle_filled(kc, (knob_r - 1.4 * s).max(2.0 * s), fill_col);
    }
    let _ = id;
    (dragged_pos, wheel_dir)
}

#[allow(clippy::too_many_arguments)]
fn render_toolbox_volume_mixer(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    body: &PawPanelBodyData<'_>,
    accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) {
    let snap = state.audio_snapshot.clone();
    let vol_cfg = &body.settings.toolbox.volume;

    let Some(dev) = snap.active_device().cloned() else {
        let r = ui.available_rect_before_wrap();
        paint_ios_group_card(ui.painter(), r, 12.0 * s, skin, s);
        ui.allocate_new_ui(
            egui::UiBuilder::new()
                .max_rect(r)
                .layout(egui::Layout::top_down(egui::Align::Center)),
            |ui| {
                ui.add_space(((r.height() - 16.0 * s) * 0.5).max(12.0 * s));
                let g = ui.painter().layout_no_wrap(
                    if snap.available {
                        "未检测到可用音频输出设备".to_string()
                    } else {
                        "正在连接 Windows 音频混音器…".to_string()
                    },
                    tfont(Surface::Panel, TypeRole::Footnote, s),
                    skin.text_secondary,
                );
                let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                paint_crisp_galley(ui.painter(), tr.min, g, skin.text_secondary);
            },
        );
        return;
    };

    // 快捷键（+/-）调整主设备音量，走 VolumeKeys 规则
    if !ui.ctx().wants_keyboard_input() {
        let key_dir = ui.input(|i| {
            if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                1
            } else if i.key_pressed(egui::Key::Minus) {
                -1
            } else {
                0
            }
        });
        if key_dir != 0 {
            out.commands
                .push(StageCommand::AudioMixer(AudioMixerCommand::StepMasterVolume {
                    device_id: dev.id.clone(),
                    direction: key_dir,
                    source: VolumeAdjustSource::VolumeKeys,
                }));
        }
    }

    let cap_opt = vol_cfg.ceiling_for(&dev.id);
    let cap_pct = vol_cfg.ceiling_percent_for(&dev.id);
    let dev_count = snap.devices.len();
    let multi_dev = dev_count > 1;
    let readout = format_volume_readout(dev.volume, vol_cfg.algorithm);
    let slider_pos = scalar_to_slider(dev.volume, vol_cfg.algorithm);
    let ceiling_slider_pos = cap_opt.map(|c| scalar_to_slider(c, vol_cfg.algorithm));

    ui.spacing_mut().item_spacing.y = 0.0;

    let total_w = ui.available_width();
    let layout = AudioRowLayout::compute(total_w, vol_cfg.algorithm, s);

    // 1. 顶部淡蓝主设备总音量条（与下方每条应用音量严格同列对齐）
    let master_card_h = 28.0 * s;
    let (master_card_r, _) =
        ui.allocate_exact_size(Vec2::new(total_w, master_card_h), Sense::hover());
    let master_r = 9.5 * s;
    let master_bg = if skin.is_dark {
        mix_tint(ios_group_fill(skin), IOS_BLUE, 0.22)
    } else {
        Color32::from_rgb(0xEB, 0xF4, 0xFF)
    };
    let master_border = if skin.is_dark {
        Color32::from_rgba_unmultiplied(IOS_BLUE.r(), IOS_BLUE.g(), IOS_BLUE.b(), 68)
    } else {
        Color32::from_rgb(0xCF, 0xE3, 0xFB)
    };
    ui.painter().rect_filled(master_card_r, master_r, master_bg);
    ui.painter().rect_stroke(
        master_card_r,
        master_r,
        Stroke::new(0.85_f32, master_border),
        StrokeKind::Inside,
    );

    let inner_master = Rect::from_min_max(
        Pos2::new(master_card_r.left() + layout.pad_x, master_card_r.top() + 1.5 * s),
        Pos2::new(
            master_card_r.right() - layout.pad_x - layout.right_gutter,
            master_card_r.bottom() - 1.5 * s,
        ),
    );

    let is_headphone = {
        let full_low = dev.full_name.to_lowercase();
        let title_low = dev.title.to_lowercase();
        const HP_KEYS: [&str; 7] = [
            "耳机",
            "headphone",
            "headset",
            "earphone",
            "buds",
            "airpods",
            "蓝牙",
        ];
        HP_KEYS
            .iter()
            .any(|k| full_low.contains(k) || title_low.contains(k))
    };

    let mut switch_default_dev: Option<String> = None;
    let mut toggle_master_mute = false;
    let mut master_dragged = None;
    let mut master_wheel = 0i32;

    ui.allocate_new_ui(
        egui::UiBuilder::new()
            .max_rect(inner_master)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = layout.col_gap;

            // Col 1：清透纯蓝耳机/扬声器线框图标
            let (ir, _) = ui.allocate_exact_size(
                Vec2::new(layout.icon_sz, inner_master.height()),
                Sense::hover(),
            );
            let dev_icon_col = if dev.muted {
                skin.text_muted
            } else if skin.is_dark {
                Color32::from_rgb(0x60, 0xA5, 0xFA)
            } else {
                IOS_BLUE
            };
            if is_headphone {
                paint_headphone_glyph(ui.painter(), ir.center(), 13.5 * s, dev_icon_col);
            } else {
                paint_speaker_glyph(
                    ui.painter(),
                    ir.center(),
                    13.0 * s,
                    dev.volume,
                    dev.muted,
                    dev_icon_col,
                );
            }

            // Col 2：双行堆叠设备名 + 「总音量」（多设备时支持点击切换输出设备）
            let (nr, nresp) = ui.allocate_exact_size(
                Vec2::new(layout.name_w, inner_master.height()),
                if multi_dev {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            if multi_dev && nresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                if let Some(cur_idx) = snap.devices.iter().position(|d| d.id == dev.id) {
                    switch_default_dev =
                        Some(snap.devices[(cur_idx + 1) % dev_count].id.clone());
                }
            }
            let dup_title = snap
                .devices
                .iter()
                .filter(|d| d.title == dev.title)
                .count()
                > 1;
            let base_title = if dup_title {
                if let Some(tag) =
                    crate::assist::audio_mixer::short_device_adapter_tag(&dev.subtitle)
                {
                    format!("{}·{}", dev.title, tag)
                } else {
                    dev.title.clone()
                }
            } else {
                dev.title.clone()
            };
            let title_str = if multi_dev {
                format!("{base_title} ▾")
            } else {
                base_title
            };
            let gt = fit_single_line_galley(
                ui.painter(),
                &title_str,
                tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Bold, s),
                skin.text_primary,
                nr.width(),
            );
            let gsub = fit_single_line_galley(
                ui.painter(),
                "总音量",
                tfont(Surface::Panel, TypeRole::Caption, s * 0.85),
                skin.text_muted,
                nr.width(),
            );
            let line_gap = 0.5 * s;
            let stack_h = gt.size().y + line_gap + gsub.size().y;
            let y_top = nr.center().y - stack_h * 0.5;
            let y_bot = y_top + gt.size().y + line_gap;
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(nr.left(), y_top),
                gt,
                skin.text_primary,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(nr.left(), y_bot),
                gsub,
                skin.text_muted,
            );

            // Col 3：统一细轨蓝芯白环音量滑条
            let (dragged, wheel_dir) = paint_bolume_slider(
                ui,
                ui.id().with(("bolume_master", &dev.id)),
                layout.slider_w,
                inner_master.height(),
                4.2 * s,
                slider_pos,
                dev.peak,
                dev.muted,
                ceiling_slider_pos,
                true,
                accent,
                skin,
                s,
            );
            master_dragged = dragged;
            master_wheel = wheel_dir;

            // Col 4：右对齐等宽百分比读数
            let readout_col = if dev.muted {
                skin.text_muted
            } else if cap_pct.is_some() {
                ensure_contrast_over(IOS_ORANGE, master_bg, 3.6)
            } else {
                skin.text_primary
            };
            let gv = ui.painter().layout_no_wrap(
                readout.clone(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
                readout_col,
            );
            let (vr, _) = ui.allocate_exact_size(
                Vec2::new(layout.readout_w, inner_master.height()),
                Sense::hover(),
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    vr.right() - gv.size().x,
                    vr.center().y - gv.mesh_bounds.center().y,
                ),
                gv,
                readout_col,
            );

            // Col 5：清爽单色喇叭静音切换（静音转红）
            let (mr, mresp) = ui.allocate_exact_size(
                Vec2::new(layout.mute_w, inner_master.height()),
                Sense::click(),
            );
            let mresp = mresp.on_hover_cursor(CursorIcon::PointingHand);
            mresp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    if dev.muted { "取消静音" } else { "静音" },
                )
            });
            if mresp.hovered() || dev.muted {
                let bg = if dev.muted {
                    Color32::from_rgba_unmultiplied(IOS_RED.r(), IOS_RED.g(), IOS_RED.b(), 32)
                } else {
                    skin.hover_fill
                };
                ui.painter().circle_filled(mr.center(), 8.8 * s, bg);
            }
            let spk_col = if dev.muted {
                ensure_contrast_over(IOS_RED, master_bg, 3.6)
            } else if mresp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            };
            paint_speaker_glyph(
                ui.painter(),
                mr.center(),
                12.0 * s,
                dev.volume,
                dev.muted,
                spk_col,
            );
            if mresp.clicked() {
                toggle_master_mute = true;
            }
        },
    );

    if let Some(next_id) = switch_default_dev {
        out.commands
            .push(StageCommand::AudioMixer(AudioMixerCommand::SetDefaultDevice {
                device_id: next_id,
            }));
    }
    if toggle_master_mute {
        out.commands
            .push(StageCommand::AudioMixer(AudioMixerCommand::ToggleMasterMute {
                device_id: dev.id.clone(),
            }));
    }
    if let Some(pos) = master_dragged {
        let scalar = slider_to_scalar(pos, vol_cfg.algorithm, cap_opt);
        out.commands
            .push(StageCommand::AudioMixer(AudioMixerCommand::SetMasterVolume {
                device_id: dev.id.clone(),
                scalar,
                source: VolumeAdjustSource::PanelSlider,
            }));
    }
    if master_wheel != 0 {
        out.commands
            .push(StageCommand::AudioMixer(AudioMixerCommand::StepMasterVolume {
                device_id: dev.id.clone(),
                direction: master_wheel,
                source: VolumeAdjustSource::Wheel,
            }));
    }

    ui.add_space(4.5 * s);

    // 2. 各运行中应用的独立音量卡片（展示全部音频会话，每页严格舒适展示 3 行，4+ 应用顺滑滚动本列表）
    let list_card_h = ui.available_height().max(52.0 * s);
    let (list_card_r, _) =
        ui.allocate_exact_size(Vec2::new(total_w, list_card_h), Sense::hover());
    paint_ios_group_card(ui.painter(), list_card_r, 9.5 * s, skin, s);

    if snap.apps.is_empty() {
        ui.allocate_new_ui(
            egui::UiBuilder::new()
                .max_rect(list_card_r)
                .layout(egui::Layout::top_down(egui::Align::Center)),
            |ui| {
                ui.add_space((list_card_h * 0.5 - 7.0 * s).max(12.0 * s));
                let g = ui.painter().layout_no_wrap(
                    "暂无发声应用，播放音乐、视频或语音通话时将自动列出".to_string(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_muted,
                );
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                paint_crisp_galley(ui.painter(), r.min, g, skin.text_muted);
            },
        );
        return;
    }

    let inner_list = Rect::from_min_max(
        Pos2::new(list_card_r.left() + layout.pad_x, list_card_r.top() + 0.5 * s),
        Pos2::new(list_card_r.right() - 2.0 * s, list_card_r.bottom() - 0.5 * s),
    );
    // 按可见区域精确均分 3 行，确保一页恰好展示 3 行舒展应用（第 4 行不露半截），4+ 应用仅滚动中间列表
    let row_h = (inner_list.height() / 3.0).max(20.0 * s);
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner_list), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("paw_toolbox_audio_apps_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .max_height(inner_list.height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let total_apps = snap.apps.len();
                let allow_app_wheel = total_apps <= 3;
                for (idx, app) in snap.apps.iter().enumerate() {
                    render_audio_app_row(
                        ui,
                        &dev,
                        app,
                        vol_cfg,
                        &layout,
                        row_h,
                        allow_app_wheel,
                        accent,
                        skin,
                        s,
                        out,
                    );
                    if idx + 1 < total_apps {
                        let y = ui.cursor().top();
                        paint_ios_inset_divider(
                            ui.painter(),
                            inner_list.left() + layout.icon_sz + layout.col_gap,
                            list_card_r.right() - layout.pad_x - layout.right_gutter,
                            y,
                            skin,
                        );
                    }
                }
            });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_audio_app_row(
    ui: &mut egui::Ui,
    dev: &AudioDeviceSnapshot,
    app: &AudioAppSession,
    vol_cfg: &VolumeMixerConfig,
    layout: &AudioRowLayout,
    row_h: f32,
    allow_wheel: bool,
    accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) {
    let target_dev_id = if app.device_id.is_empty() {
        &dev.id
    } else {
        &app.device_id
    };
    let row_w = layout.icon_sz
        + layout.name_w
        + layout.slider_w
        + layout.readout_w
        + layout.mute_w
        + layout.col_gap * 4.0;
    let is_live = !app.muted && (app.active || app.peak > 0.005);

    ui.allocate_ui_with_layout(
        Vec2::new(row_w, row_h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = layout.col_gap;

            // Col 1：应用真实图标或系统声音音符标（与顶部主设备图标严格同列宽）
            let (slot_r, _) =
                ui.allocate_exact_size(Vec2::new(layout.icon_sz, row_h), Sense::hover());
            let draw_sz = (layout.icon_sz - 1.0 * s).min(row_h - 4.5 * s).max(13.0 * s);
            let ir = Rect::from_center_size(slot_r.center(), Vec2::splat(draw_sz));
            if app.is_system {
                ui.painter().rect_filled(ir, 3.8 * s, ios_well_fill(skin));
                paint_system_sound_icon(
                    ui.painter(),
                    ir.center(),
                    10.5 * s,
                    skin.text_secondary,
                );
            } else if let Some(tex_id) = app
                .icon
                .as_deref()
                .and_then(|ic| resolve_app_icon_texture(ui.ctx(), &app.app_key, ic))
            {
                ui.painter().image(
                    tex_id,
                    ir,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                let bg = mix_tint(
                    ios_group_fill(skin),
                    IOS_BLUE,
                    if skin.is_dark { 0.30 } else { 0.16 },
                );
                ui.painter()
                    .rect_filled(ir, 3.8 * s, Color32::from_rgb(bg.r(), bg.g(), bg.b()));
                let initial = app
                    .display_name
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "A".to_string());
                let gi = ui.painter().layout_no_wrap(
                    initial,
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s * 0.90),
                    skin.text_primary,
                );
                paint_crisp_galley(
                    ui.painter(),
                    ir.center() - gi.mesh_bounds.center().to_vec2(),
                    gi,
                    skin.text_primary,
                );
            }
            if is_live && !app.is_system {
                let dot_c = Pos2::new(ir.right() - 0.5 * s, ir.bottom() - 0.5 * s);
                ui.painter()
                    .circle_filled(dot_c, 2.8 * s, ios_group_fill(skin));
                ui.painter().circle_filled(dot_c, 1.9 * s, IOS_GREEN);
            }

            // Col 2：应用名（跨设备通话应用如免提耳机微信通话附轻后缀标识）
            let label_str = match app.device_tag.as_deref() {
                Some(tag) if !tag.is_empty() => format!("{}·{}", app.display_name, tag),
                _ => app.display_name.clone(),
            };
            let gn = fit_single_line_galley(
                ui.painter(),
                &label_str,
                tfont_w(
                    Surface::Panel,
                    TypeRole::Caption,
                    if is_live {
                        Weight::Medium
                    } else {
                        Weight::Regular
                    },
                    s,
                ),
                if app.muted {
                    skin.text_muted
                } else {
                    skin.text_primary
                },
                layout.name_w,
            );
            let (nr, _) = ui.allocate_exact_size(Vec2::new(layout.name_w, row_h), Sense::hover());
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(nr.left(), nr.center().y - gn.mesh_bounds.center().y),
                gn,
                if app.muted {
                    skin.text_muted
                } else {
                    skin.text_primary
                },
            );

            // Col 3：与顶部主音量条严格像素垂直对齐的统一细轨滑条
            let pos = scalar_to_slider(app.volume, vol_cfg.algorithm);
            let (dragged, wheel_dir) = paint_bolume_slider(
                ui,
                ui.id().with(("bolume_app", target_dev_id, &app.app_key)),
                layout.slider_w,
                row_h,
                4.2 * s,
                pos,
                app.peak,
                app.muted,
                None,
                allow_wheel,
                accent,
                skin,
                s,
            );
            if let Some(p) = dragged {
                let scalar = slider_to_scalar(p, vol_cfg.algorithm, None);
                out.commands
                    .push(StageCommand::AudioMixer(AudioMixerCommand::SetAppVolume {
                        device_id: target_dev_id.to_string(),
                        app_key: app.app_key.clone(),
                        scalar,
                        source: VolumeAdjustSource::AppVolume,
                    }));
            }
            if wheel_dir != 0 {
                out.commands
                    .push(StageCommand::AudioMixer(AudioMixerCommand::StepAppVolume {
                        device_id: target_dev_id.to_string(),
                        app_key: app.app_key.clone(),
                        direction: wheel_dir,
                        source: VolumeAdjustSource::Wheel,
                    }));
            }

            // Col 4：右对齐等宽音量读数
            let txt = format_volume_readout(app.volume, vol_cfg.algorithm);
            let val_col = if app.muted {
                skin.text_muted
            } else {
                skin.text_secondary
            };
            let gv =
                ui.painter()
                    .layout_no_wrap(txt, tfont(Surface::Panel, TypeRole::Caption, s), val_col);
            let (vr, _) =
                ui.allocate_exact_size(Vec2::new(layout.readout_w, row_h), Sense::hover());
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    vr.right() - gv.size().x,
                    vr.center().y - gv.mesh_bounds.center().y,
                ),
                gv,
                val_col,
            );

            // Col 5：单应用静音钮
            let (mr, mresp) =
                ui.allocate_exact_size(Vec2::new(layout.mute_w, row_h), Sense::click());
            let mresp = mresp.on_hover_cursor(CursorIcon::PointingHand);
            mresp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    if app.muted {
                        "取消应用静音"
                    } else {
                        "应用静音"
                    },
                )
            });
            if mresp.hovered() || app.muted {
                let bg = if app.muted {
                    Color32::from_rgba_unmultiplied(IOS_RED.r(), IOS_RED.g(), IOS_RED.b(), 30)
                } else {
                    skin.hover_fill
                };
                ui.painter().circle_filled(mr.center(), 8.0 * s, bg);
            }
            let scol = if app.muted {
                ensure_contrast_over(IOS_RED, ios_group_fill(skin), 3.6)
            } else if mresp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            };
            paint_speaker_glyph(
                ui.painter(),
                mr.center(),
                11.2 * s,
                app.volume,
                app.muted,
                scol,
            );
            if mresp.clicked() {
                out.commands
                    .push(StageCommand::AudioMixer(AudioMixerCommand::ToggleAppMute {
                        device_id: target_dev_id.to_string(),
                        app_key: app.app_key.clone(),
                    }));
            }
        },
    );
}
