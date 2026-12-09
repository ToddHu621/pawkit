//! 按需激活的实时折射液态玻璃材质系统（WGSL + 桌面底片低频抓屏）：
//! - 仅在 `DesktopSkinPreset::LiquidGlass` 且当前运行于 `wgpu`（DX12 / Vulkan）时激活；
//! - 默认皮肤（流光幻彩）及其他皮肤下零线程、零抓屏、零着色器开销；
//! - 任何初始化或运行异常均记录至 `material.log` 并无缝退回现有 DWM / 矢量化液态玻璃，绝不黑框或崩溃。

pub mod backdrop;
pub mod pipeline;

use crate::config::DesktopSkinPreset;
use backdrop::BackdropFrame;
use eframe::egui;
use eframe::wgpu;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const GLASS_WGSL_SOURCE: &str = include_str!("glass.wgsl");

static MATERIAL_FALLBACK_DISABLED: AtomicBool = AtomicBool::new(false);

const ACTIVE_BACKDROP_KEY: &str = "pawkit_material_backdrop_frame";
const ACTIVE_WGPU_FORMAT_KEY: &str = "pawkit_material_wgpu_target_format";

/// 仅当选择液态玻璃且当前后端支持 wgpu 时才允许激活实时折射。
pub fn should_activate_wgsl_refraction(skin: DesktopSkinPreset, wgpu_active: bool) -> bool {
    skin == DesktopSkinPreset::LiquidGlass && wgpu_active && !is_material_fallback_disabled()
}

pub fn is_material_fallback_disabled() -> bool {
    MATERIAL_FALLBACK_DISABLED.load(Ordering::Acquire)
}

pub fn record_material_fallback_once(reason: &str) {
    if !MATERIAL_FALLBACK_DISABLED.swap(true, Ordering::AcqRel) {
        crate::shell::diagnostics::append_bounded_log("material.log", reason, 64 * 1024);
    }
}

pub fn set_active_wgpu_target_format(ctx: &egui::Context, format: Option<wgpu::TextureFormat>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(ACTIVE_WGPU_FORMAT_KEY), format));
}

pub fn active_wgpu_target_format(ctx: &egui::Context) -> Option<wgpu::TextureFormat> {
    ctx.data(|d| {
        d.get_temp::<Option<wgpu::TextureFormat>>(egui::Id::new(ACTIVE_WGPU_FORMAT_KEY))
    })
    .flatten()
}

pub fn set_active_material_backdrop(ctx: &egui::Context, frame: Option<Arc<BackdropFrame>>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(ACTIVE_BACKDROP_KEY), frame));
}

pub fn active_material_backdrop(ctx: &egui::Context) -> Option<Arc<BackdropFrame>> {
    ctx.data(|d| d.get_temp::<Option<Arc<BackdropFrame>>>(egui::Id::new(ACTIVE_BACKDROP_KEY)))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::DesktopSkinPalette;
    use std::time::Duration;

    #[test]
    fn wgsl_refraction_gates_strictly_to_liquid_glass_on_wgpu_and_falls_back_gracefully() {
        assert!(!should_activate_wgsl_refraction(
            DesktopSkinPreset::FluidCloud,
            true
        ));
        assert!(!should_activate_wgsl_refraction(
            DesktopSkinPreset::LiquidGlass,
            false
        ));
        assert!(should_activate_wgsl_refraction(
            DesktopSkinPreset::LiquidGlass,
            true
        ));

        // 验证 WGSL 源码关键入口与 Uniform 结构完整
        assert!(GLASS_WGSL_SOURCE.contains("fn vs_main"));
        assert!(GLASS_WGSL_SOURCE.contains("fn fs_main"));
        assert!(GLASS_WGSL_SOURCE.contains("sd_rounded_box"));
        assert!(GLASS_WGSL_SOURCE.contains("struct GlassUniforms"));

        // Uniform 打包严格 48 字节
        let u = pipeline::GlassUniforms {
            rect_size_radius_refract: [240.0, 36.0, 18.0, 11.5],
            tint_rgba: [0.95, 0.97, 1.0, 0.32],
            light_params: [0.5, 0.2, 0.8, 1.0],
        };
        assert_eq!(u.to_bytes().len(), 48);

        // 抓屏退避严格单调递增
        assert_eq!(backdrop::retry_backoff_for_failures(0), Duration::from_millis(250));
        assert_eq!(backdrop::retry_backoff_for_failures(1), Duration::from_millis(600));
        assert_eq!(backdrop::retry_backoff_for_failures(2), Duration::from_millis(1500));
        assert_eq!(backdrop::retry_backoff_for_failures(5), Duration::from_millis(4000));

        // 无 wgpu 目标格式时优雅返回 false（零开销回退现有液态玻璃）
        let ctx = egui::Context::default();
        let skin = DesktopSkinPalette::liquid_glass();
        let mut called = false;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            called = pipeline::try_add_liquid_glass_refraction_callback(
                &p,
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(200.0, 36.0)),
                18.0,
                &skin,
                1.0,
                [0.5, 0.5],
                0.5,
            );
        });
        assert!(!called, "无 wgpu 渲染态或底片帧时必须优雅回退");
    }
}
