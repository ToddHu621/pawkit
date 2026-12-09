//! 图形后端自动降级与双向回退：`Glow` (OpenGL) <-> `Wgpu` (Direct3D 12 -> Vulkan)。

use crate::shell::diagnostics;

/// 小兜同时存在的纹理只有几十张。DX12 会按绑定上限预建整张描述符表：
/// 默认 100 万项约 61MB，65536 项约 4MB，仍有上千倍余量。
const MAX_BINDINGS: u32 = 65_536;

fn small_memory_blocks(
    descriptor: eframe::wgpu::DeviceDescriptor<'static>,
) -> eframe::wgpu::DeviceDescriptor<'static> {
    let required_limits = eframe::wgpu::Limits {
        max_non_sampler_bindings: MAX_BINDINGS,
        ..descriptor.required_limits.clone()
    };
    eframe::wgpu::DeviceDescriptor {
        memory_hints: eframe::wgpu::MemoryHints::MemoryUsage,
        required_limits,
        ..descriptor
    }
}

fn compatible(
    mut options: eframe::NativeOptions,
    backends: eframe::wgpu::Backends,
) -> eframe::NativeOptions {
    options.renderer = eframe::Renderer::Wgpu;
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = backends;
        setup.power_preference = eframe::wgpu::PowerPreference::LowPower;
        // 默认的 Performance 让 DX12 分配器按 256MB 显存块 + 64MB 上传块预留。核显没有独立显存，
        // 这些都会算进小兜进程内存。小兜的纹理只有几 MB，按小块分配即可。
        let base = setup.device_descriptor.clone();
        setup.device_descriptor =
            std::sync::Arc::new(move |adapter| small_memory_blocks(base(adapter)));
    }
    options
}

fn opengl(mut options: eframe::NativeOptions) -> eframe::NativeOptions {
    options.renderer = eframe::Renderer::Glow;
    options
}

fn launch_opengl(
    options: eframe::NativeOptions,
    launch: &mut impl FnMut(eframe::NativeOptions) -> eframe::Result<()>,
) -> eframe::Result<()> {
    let gl_options = opengl(options);
    let retry_options = (gl_options.multisampling > 0).then(|| {
        let mut opts = gl_options.clone();
        opts.multisampling = 0;
        opts
    });
    match launch(gl_options) {
        Err(
            eframe::Error::OpenGL(_)
            | eframe::Error::Glutin(_)
            | eframe::Error::NoGlutinConfigs(..),
        ) if retry_options.is_some() => launch(retry_options.unwrap()),
        result => result,
    }
}

fn launch_compatible(
    options: eframe::NativeOptions,
    prefer_vulkan: bool,
    launch: &mut impl FnMut(eframe::NativeOptions) -> eframe::Result<()>,
) -> eframe::Result<()> {
    let (first, second) = if prefer_vulkan {
        (eframe::wgpu::Backends::VULKAN, eframe::wgpu::Backends::DX12)
    } else {
        (eframe::wgpu::Backends::DX12, eframe::wgpu::Backends::VULKAN)
    };
    diagnostics::set_vulkan_active(first == eframe::wgpu::Backends::VULKAN);
    match launch(compatible(options.clone(), first)) {
        Err(eframe::Error::Wgpu(_)) => {
            diagnostics::set_vulkan_active(second == eframe::wgpu::Backends::VULKAN);
            launch(compatible(options, second))
        }
        result => result,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RendererOverride {
    Auto,
    OpenGl,
    WgpuDx12First,
    WgpuVulkanFirst,
}

fn parse_renderer_override(raw: &str) -> RendererOverride {
    match raw.trim().to_ascii_lowercase().as_str() {
        "opengl" | "gl" | "glow" => RendererOverride::OpenGl,
        "wgpu" | "dx12" | "d3d12" => RendererOverride::WgpuDx12First,
        "vulkan" | "vk" => RendererOverride::WgpuVulkanFirst,
        _ => RendererOverride::Auto,
    }
}

fn env_renderer_override() -> RendererOverride {
    std::env::var("PAWKIT_RENDERER")
        .or_else(|_| std::env::var("PEEKO_RENDERER"))
        .or_else(|_| std::env::var("JINBAO_RENDERER"))
        .ok()
        .map(|value| parse_renderer_override(&value))
        .unwrap_or(RendererOverride::Auto)
}

#[cfg(test)]
fn run_with(
    forced: bool,
    prefer_compat: bool,
    options: eframe::NativeOptions,
    launch: impl FnMut(eframe::NativeOptions) -> eframe::Result<()>,
) -> eframe::Result<()> {
    let override_mode = if forced {
        RendererOverride::WgpuDx12First
    } else {
        RendererOverride::Auto
    };
    run_with_override(override_mode, prefer_compat, false, options, launch)
}

fn run_with_override(
    override_mode: RendererOverride,
    prefer_compat: bool,
    prefer_vulkan: bool,
    options: eframe::NativeOptions,
    mut launch: impl FnMut(eframe::NativeOptions) -> eframe::Result<()>,
) -> eframe::Result<()> {
    match override_mode {
        RendererOverride::WgpuDx12First => {
            diagnostics::set_compat_active(true);
            return launch_compatible(options, false, &mut launch);
        }
        RendererOverride::WgpuVulkanFirst => {
            diagnostics::set_compat_active(true);
            return launch_compatible(options, true, &mut launch);
        }
        RendererOverride::OpenGl => {
            diagnostics::set_compat_active(false);
            diagnostics::set_vulkan_active(false);
            return launch_opengl(options, &mut launch);
        }
        RendererOverride::Auto => {}
    }
    if prefer_compat || prefer_vulkan {
        // 兼容渲染是被要求的（设置或崩溃标记），但这台电脑可能根本没有 DX12 / Vulkan 设备
        // （远程桌面、虚拟机、只有基本显示适配器、老显卡）。这时退回 OpenGL，确保仍能正常启动。
        diagnostics::set_compat_active(true);
        let error = match launch_compatible(options.clone(), prefer_vulkan, &mut launch) {
            Err(error @ eframe::Error::Wgpu(_)) => error,
            result => return result,
        };
        diagnostics::set_compat_active(false);
        diagnostics::set_vulkan_active(false);
        return launch_opengl(options, &mut launch).map_err(|fallback| {
            eframe::Error::AppCreation(
                format!(
                    "Direct3D 12 / Vulkan 兼容渲染无法启动：{error}\nOpenGL 也无法启动：{fallback}\n请检查显卡驱动后重试。"
                )
                .into(),
            )
        });
    }
    diagnostics::set_compat_active(false);
    diagnostics::set_vulkan_active(false);
    let fallback_options = options.clone();
    let error = match launch_opengl(options, &mut launch) {
        Ok(()) => return Ok(()),
        Err(
            error @ (eframe::Error::OpenGL(_)
            | eframe::Error::Glutin(_)
            | eframe::Error::NoGlutinConfigs(..)),
        ) => error,
        Err(error) => return Err(error),
    };
    diagnostics::set_compat_active(true);
    launch_compatible(fallback_options, prefer_vulkan, &mut launch).map_err(|fallback| {
        eframe::Error::AppCreation(
            format!(
                "OpenGL 初始化失败：{error}\nDirect3D 12 / Vulkan 兼容渲染也无法启动：{fallback}\n请检查显卡驱动后重试。"
            )
            .into(),
        )
    })
}

pub fn run(
    options: eframe::NativeOptions,
    prefer_compat: bool,
    launch: impl FnMut(eframe::NativeOptions) -> eframe::Result<()>,
) -> eframe::Result<()> {
    run_with_vulkan_pref(options, prefer_compat, false, launch)
}

pub fn run_with_vulkan_pref(
    options: eframe::NativeOptions,
    prefer_compat: bool,
    prefer_vulkan: bool,
    launch: impl FnMut(eframe::NativeOptions) -> eframe::Result<()>,
) -> eframe::Result<()> {
    run_with_override(
        env_renderer_override(),
        prefer_compat,
        prefer_vulkan,
        options,
        launch,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static COMPAT_STATE_LOCK: Mutex<()> = Mutex::new(());

    fn no_adapter(reason: &str) -> eframe::Error {
        eframe::Error::Wgpu(eframe::egui_wgpu::WgpuError::NoSuitableAdapterFound(
            reason.into(),
        ))
    }

    #[test]
    fn opengl_failure_automatically_falls_back_to_dx12_then_vulkan() {
        let _guard = COMPAT_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut backends = Vec::new();
        let res = run(eframe::NativeOptions::default(), false, |opts| {
            if opts.renderer == eframe::Renderer::Glow {
                return Err(eframe::Error::OpenGL(
                    "requires OpenGL 2.0+".to_string().into(),
                ));
            }
            let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = opts.wgpu_options.wgpu_setup
            else {
                panic!("应创建 Wgpu 配置");
            };
            backends.push(setup.instance_descriptor.backends);
            if backends.len() == 1 {
                Err(no_adapter("模拟 DX12 缺失"))
            } else {
                Ok(())
            }
        });
        assert!(res.is_ok());
        assert_eq!(
            backends,
            [eframe::wgpu::Backends::DX12, eframe::wgpu::Backends::VULKAN]
        );
        assert!(diagnostics::compat_active());
    }

    #[test]
    fn compatible_uses_small_memory_blocks() {
        let orig = eframe::NativeOptions::default();
        let orig_desc = match &orig.wgpu_options.wgpu_setup {
            eframe::egui_wgpu::WgpuSetup::CreateNew(setup) => setup.device_descriptor.clone(),
            _ => panic!("默认应使用 CreateNew"),
        };
        let opts = compatible(orig, eframe::wgpu::Backends::DX12);
        assert_eq!(opts.renderer, eframe::Renderer::Wgpu);
        let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = opts.wgpu_options.wgpu_setup else {
            panic!("应创建 Wgpu 配置");
        };
        assert_eq!(setup.instance_descriptor.backends, eframe::wgpu::Backends::DX12);
        assert_eq!(
            setup.power_preference,
            eframe::wgpu::PowerPreference::LowPower
        );
        assert!(
            !std::sync::Arc::ptr_eq(&orig_desc, &setup.device_descriptor),
            "compatible 应包装 device_descriptor 以启用小块显存分配"
        );

        let base = eframe::wgpu::DeviceDescriptor {
            label: Some("egui wgpu device"),
            required_limits: eframe::wgpu::Limits {
                max_texture_dimension_2d: 8192,
                ..Default::default()
            },
            ..Default::default()
        };
        let descriptor = small_memory_blocks(base);
        assert!(
            matches!(
                descriptor.memory_hints,
                eframe::wgpu::MemoryHints::MemoryUsage
            ),
            "核显上默认分块会让进程多占约 300MB"
        );
        assert_eq!(descriptor.label, Some("egui wgpu device"));
        assert_eq!(
            descriptor.required_limits.max_texture_dimension_2d, 8192,
            "保留 egui 的其他设备要求"
        );
        assert_eq!(
            descriptor.required_limits.max_non_sampler_bindings,
            65_536,
            "默认 100 万项的描述符表会多占约 61MB"
        );
    }

    #[test]
    fn prefer_compat_falls_back_to_opengl_when_wgpu_has_no_adapter() {
        let _guard = COMPAT_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut attempts = Vec::new();
        let res = run_with(false, true, eframe::NativeOptions::default(), |opts| {
            match opts.renderer {
                eframe::Renderer::Wgpu => {
                    assert!(diagnostics::compat_active());
                    let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) =
                        opts.wgpu_options.wgpu_setup
                    else {
                        panic!("应创建 Wgpu 配置");
                    };
                    attempts.push((opts.renderer, Some(setup.instance_descriptor.backends)));
                    Err(no_adapter("模拟无适配器"))
                }
                eframe::Renderer::Glow => {
                    assert!(!diagnostics::compat_active());
                    attempts.push((opts.renderer, None));
                    Ok(())
                }
            }
        });
        assert!(res.is_ok());
        assert_eq!(
            attempts,
            [
                (eframe::Renderer::Wgpu, Some(eframe::wgpu::Backends::DX12)),
                (eframe::Renderer::Wgpu, Some(eframe::wgpu::Backends::VULKAN)),
                (eframe::Renderer::Glow, None),
            ]
        );
        assert!(!diagnostics::compat_active());
    }

    #[test]
    fn forced_compat_does_not_fall_back_to_opengl() {
        let _guard = COMPAT_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut attempts = Vec::new();
        let res = run_with(true, false, eframe::NativeOptions::default(), |opts| {
            let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = opts.wgpu_options.wgpu_setup
            else {
                panic!("应创建 Wgpu 配置");
            };
            attempts.push((opts.renderer, setup.instance_descriptor.backends));
            Err(no_adapter("模拟无适配器"))
        });
        assert!(res.is_err());
        assert_eq!(
            attempts,
            [
                (eframe::Renderer::Wgpu, eframe::wgpu::Backends::DX12),
                (eframe::Renderer::Wgpu, eframe::wgpu::Backends::VULKAN),
            ]
        );
        assert!(diagnostics::compat_active());
    }

    #[test]
    fn prefer_compat_and_opengl_failures_are_both_reported() {
        let _guard = COMPAT_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let err = run_with(false, true, eframe::NativeOptions::default(), |opts| {
            if opts.renderer == eframe::Renderer::Wgpu {
                Err(no_adapter("无 DX12/Vulkan 设备"))
            } else {
                Err(eframe::Error::OpenGL(
                    "requires OpenGL 2.0+".to_string().into(),
                ))
            }
        })
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("无 DX12/Vulkan 设备") && err.contains("requires OpenGL 2.0+"),
            "{err}"
        );
        assert!(!diagnostics::compat_active());
    }

    #[test]
    fn opengl_msaa_failure_retries_without_msaa_before_wgpu_fallback() {
        let _guard = COMPAT_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut attempts = Vec::new();
        let opts = eframe::NativeOptions {
            multisampling: 4,
            ..Default::default()
        };
        let res = run_with(false, false, opts.clone(), |o| {
            attempts.push((o.renderer, o.multisampling));
            if o.renderer == eframe::Renderer::Glow && o.multisampling > 0 {
                Err(eframe::Error::OpenGL("no msaa config".to_string().into()))
            } else {
                Ok(())
            }
        });
        assert!(res.is_ok());
        assert_eq!(
            attempts,
            [(eframe::Renderer::Glow, 4), (eframe::Renderer::Glow, 0)]
        );
        assert!(!diagnostics::compat_active());

        let mut fallback_attempts = Vec::new();
        let res = run_with(false, false, opts, |o| {
            fallback_attempts.push((o.renderer, o.multisampling));
            if o.renderer == eframe::Renderer::Glow {
                Err(eframe::Error::OpenGL("gl unavailable".to_string().into()))
            } else {
                Ok(())
            }
        });
        assert!(res.is_ok());
        assert_eq!(
            fallback_attempts,
            [
                (eframe::Renderer::Glow, 4),
                (eframe::Renderer::Glow, 0),
                (eframe::Renderer::Wgpu, 4),
            ]
        );
        assert!(diagnostics::compat_active());
    }

    #[test]
    fn prefer_vulkan_and_pawkit_renderer_override_select_expected_order() {
        let _guard = COMPAT_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(parse_renderer_override("vulkan"), RendererOverride::WgpuVulkanFirst);
        assert_eq!(parse_renderer_override("wgpu"), RendererOverride::WgpuDx12First);
        assert_eq!(parse_renderer_override("opengl"), RendererOverride::OpenGl);
        assert_eq!(parse_renderer_override(""), RendererOverride::Auto);

        let mut backends = Vec::new();
        let res = run_with_override(
            RendererOverride::Auto,
            true,
            true,
            eframe::NativeOptions::default(),
            |opts| {
                if opts.renderer == eframe::Renderer::Wgpu {
                    let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) =
                        opts.wgpu_options.wgpu_setup
                    else {
                        panic!("expected CreateNew");
                    };
                    backends.push(setup.instance_descriptor.backends);
                    if backends.len() == 1 {
                        Err(no_adapter("模拟 Vulkan 缺失"))
                    } else {
                        Ok(())
                    }
                } else {
                    Ok(())
                }
            },
        );
        assert!(res.is_ok());
        assert_eq!(
            backends,
            [eframe::wgpu::Backends::VULKAN, eframe::wgpu::Backends::DX12]
        );
    }
}
