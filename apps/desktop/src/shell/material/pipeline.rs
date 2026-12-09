//! `egui_wgpu` WGSL 液态玻璃实时折射渲染管线：
//! - 严格按需创建，仅在 `LiquidGlass` + `wgpu` 后端且桌面底片就绪时注入绘制回调；
//! - 若显卡驱动不支持或管线创建失败，立即记录诊断日志并无缝回退至现有矢量化/DWM 液态玻璃，绝不产生黑框或崩溃。

use super::backdrop::BackdropFrame;
use super::{active_material_backdrop, is_material_fallback_disabled, record_material_fallback_once, GLASS_WGSL_SOURCE};
use crate::ui::theme::DesktopSkinPalette;
use eframe::egui::{self, Rect};
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor};
use eframe::wgpu;
use std::sync::Arc;

/// 48 字节对齐的 WGSL Uniform 块（与 `glass.wgsl` 的 `GlassUniforms` 严格一致）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassUniforms {
    pub rect_size_radius_refract: [f32; 4],
    pub tint_rgba: [f32; 4],
    pub light_params: [f32; 4],
}

impl GlassUniforms {
    pub fn to_bytes(&self) -> [u8; 48] {
        let mut out = [0u8; 48];
        let mut offset = 0usize;
        for arr in [
            self.rect_size_radius_refract,
            self.tint_rgba,
            self.light_params,
        ] {
            for v in arr {
                out[offset..offset + 4].copy_from_slice(&v.to_le_bytes());
                offset += 4;
            }
        }
        out
    }
}

struct GlassPipelineResource {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    tex: Option<wgpu::Texture>,
    tex_size: (u32, u32),
    tex_gen: u64,
    bind_group: Option<wgpu::BindGroup>,
}

impl GlassPipelineResource {
    fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pawkit_liquid_glass_wgsl"),
            source: wgpu::ShaderSource::Wgsl(GLASS_WGSL_SOURCE.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pawkit_liquid_glass_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(48),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pawkit_liquid_glass_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pawkit_liquid_glass_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pawkit_liquid_glass_uniforms"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pawkit_liquid_glass_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            pipeline,
            bind_group_layout,
            uniform_buf,
            sampler,
            tex: None,
            tex_size: (0, 0),
            tex_gen: 0,
            bind_group: None,
        }
    }

    fn upload_frame_if_needed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &BackdropFrame,
    ) {
        if frame.width == 0 || frame.height == 0 {
            return;
        }
        let expected_len = (frame.width as usize) * (frame.height as usize) * 4;
        if frame.rgba.len() != expected_len {
            return;
        }
        let recreate = self.tex.is_none() || self.tex_size != (frame.width, frame.height);
        if recreate {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("pawkit_liquid_glass_backdrop"),
                size: wgpu::Extent3d {
                    width: frame.width,
                    height: frame.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("pawkit_liquid_glass_bg"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.tex = Some(tex);
            self.tex_size = (frame.width, frame.height);
            self.bind_group = Some(bg);
            self.tex_gen = 0;
        }
        if self.tex_gen != frame.generation {
            if let Some(tex) = self.tex.as_ref() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &frame.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(frame.width * 4),
                        rows_per_image: Some(frame.height),
                    },
                    wgpu::Extent3d {
                        width: frame.width,
                        height: frame.height,
                        depth_or_array_layers: 1,
                    },
                );
                self.tex_gen = frame.generation;
            }
        }
    }
}

struct GlassRefractionCallback {
    uniforms: GlassUniforms,
    frame: Arc<BackdropFrame>,
    target_format: wgpu::TextureFormat,
}

impl CallbackTrait for GlassRefractionCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if is_material_fallback_disabled() {
            return Vec::new();
        }
        if callback_resources.get::<GlassPipelineResource>().is_none() {
            let init = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                GlassPipelineResource::new(device, self.target_format)
            }));
            match init {
                Ok(res) => {
                    callback_resources.insert(res);
                }
                Err(_) => {
                    record_material_fallback_once(
                        "WGSL liquid glass pipeline initialization panicked; falling back to DWM/vector glass",
                    );
                    return Vec::new();
                }
            }
        }
        if let Some(res) = callback_resources.get_mut::<GlassPipelineResource>() {
            queue.write_buffer(&res.uniform_buf, 0, &self.uniforms.to_bytes());
            res.upload_frame_if_needed(device, queue, &self.frame);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        if is_material_fallback_disabled() {
            return;
        }
        let Some(res) = callback_resources.get::<GlassPipelineResource>() else {
            return;
        };
        let Some(bg) = res.bind_group.as_ref() else {
            return;
        };
        render_pass.set_pipeline(&res.pipeline);
        render_pass.set_bind_group(0, bg, &[]);
        render_pass.draw(0..6, 0..1);
    }
}

/// 当且仅当：`LiquidGlass` 皮肤 + `wgpu` 后端激活 + 桌面底片帧已就绪且未熔断时，
/// 注入实时折射 WGSL 回调并返回 `true`；否则零开销返回 `false`，交由现有液态玻璃绘制兜底。
#[allow(clippy::too_many_arguments)]
pub fn try_add_liquid_glass_refraction_callback(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    alpha: f32,
    light_xy: [f32; 2],
    light_presence: f32,
) -> bool {
    if !skin.is_liquid_glass || is_material_fallback_disabled() || alpha <= 0.02 {
        return false;
    }
    let Some(target_format) = super::active_wgpu_target_format(painter.ctx()) else {
        return false;
    };
    let Some(frame) = active_material_backdrop(painter.ctx()) else {
        return false;
    };
    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let w_px = (rect.width() * ppp).max(2.0);
    let h_px = (rect.height() * ppp).max(2.0);
    let r_px = (radius * ppp).clamp(1.0, w_px.min(h_px) * 0.5);

    let tint = skin.surface_glass;
    let uniforms = GlassUniforms {
        rect_size_radius_refract: [w_px, h_px, r_px, 11.5 * ppp],
        tint_rgba: [
            tint.r() as f32 / 255.0,
            tint.g() as f32 / 255.0,
            tint.b() as f32 / 255.0,
            (tint.a() as f32 / 255.0).clamp(0.18, 0.52),
        ],
        light_params: [
            light_xy[0].clamp(0.0, 1.0),
            light_xy[1].clamp(0.0, 1.0),
            light_presence.clamp(0.0, 1.0),
            alpha.clamp(0.0, 1.0),
        ],
    };

    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        GlassRefractionCallback {
            uniforms,
            frame,
            target_format,
        },
    ));
    true
}
