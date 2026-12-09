use super::*;
use crate::assist::{DiskDriveItem, GpuEngineItem, PerfMetricKind, ProcessPerfItem};

#[test]
fn perf_tab_fits_within_expanded_panel_height_and_renders_honest_telemetry() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let snap = std::sync::Arc::new(PerfSnapshot {
        cpu_pct: Some(24.0),
        cpu_cores: 16,
        per_core_pct: vec![12.0, 48.0, 22.0, 35.0, 10.0, 18.0, 25.0, 30.0],
        cpu_history: vec![18.0, 20.0, 26.0, 24.0],
        ram_pct: Some(52.0),
        ram_used_gb: Some(16.6),
        ram_total_gb: Some(32.0),
        ram_cached_gb: Some(6.4),
        ram_commit_used_gb: Some(21.0),
        ram_commit_limit_gb: Some(40.0),
        gpu_pct: Some(18.0),
        gpu_name: Some("NVIDIA GeForce RTX 4070".into()),
        gpu_history: vec![12.0, 15.0, 21.0, 18.0],
        gpu_vram_used_mb: Some(3072.0),
        gpu_vram_total_mb: Some(8192.0),
        gpu_engines: vec![
            GpuEngineItem { name: "3D".into(), pct: 18.0 },
            GpuEngineItem { name: "Copy".into(), pct: 4.0 },
        ],
        cpu_temp_c: None,
        cpu_temp_source: None,
        gpu_temp_c: None,
        cpu_power_w: None,
        gpu_power_w: None,
        power_history: Vec::new(),
        net_up_bps: Some(64.0 * 1024.0),
        net_down_bps: Some(1.8 * 1024.0 * 1024.0),
        net_down_history: vec![120_000.0, 900_000.0, 1_800_000.0],
        net_up_history: vec![16_000.0, 48_000.0, 64_000.0],
        net_period_days: 0,
        net_period_down_bytes: None,
        net_period_up_bytes: None,
        disk_used_pct: Some(61.0),
        disk_free_gb: Some(195.0),
        disk_total_gb: Some(500.0),
        disks: vec![DiskDriveItem {
            letter: "C".into(),
            used_pct: 61.0,
            free_gb: 195.0,
            total_gb: 500.0,
        }],
        disk_read_bps: Some(12.0 * 1024.0 * 1024.0),
        disk_write_bps: Some(512.0 * 1024.0),
        disk_busy_pct: Some(14.0),
        top_processes: vec![ProcessPerfItem {
            pid: 1234,
            name: "rust-analyzer.exe".into(),
            cpu_pct: 12.0,
            mem_mb: 640.0,
            gpu_pct: Some(2.0),
            instance_count: 2,
        }],
        updated_unix: 1000,
    });
    set_active_perf_snapshot(&ctx, snap);

    let mut panel = PawPanelState::default();
    let settings = Settings::default();
    let daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let now = chrono::Local::now();
    let mut measured_h = 0.0_f32;
    let full = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.set_width(356.0);
            let top = ui.cursor().top();
            let mut daily_mut = daily.clone();
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };
            let body = PawPanelBodyData {
                now,
                settings: &settings,
                daily: &mut daily_mut,
                pomo: Pomodoro::Idle,
                sedentary_secs: 0.0,
                weather: &weather,
                clip_svc: &clip_svc,
                recent_otps: &[],
                media: None,
                lyrics: None,
                calendar: None,
                bag: &bag,
                unreads_count: 0,
            };
            let mut out = PawFrameOutput::default();
            panel.render_tab_perf(ui, &body, &mut out);
            measured_h = ui.cursor().top() - top;
        });
    });

    assert!(
        measured_h <= 168.0,
        "性能页内容高度必须严格适配展开面板槽位，实测={measured_h}"
    );
    let texts: Vec<String> = full
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "24"), "应显示 CPU 百分比主数字: {texts:?}");
    assert!(texts.iter().any(|t| t == "--"), "缺失功耗传感器应诚实显示 `--`: {texts:?}");
    assert!(texts.iter().any(|t| t == "1.8M"), "应显示下载速率: {texts:?}");
    assert!(texts.iter().any(|t| t == "64K"), "应显示上传速率: {texts:?}");
    assert!(texts.iter().any(|t| t == "61%"), "应显示磁盘占用: {texts:?}");
    assert!(texts.iter().any(|t| t == "rust-analyzer"), "应显示活跃进程名: {texts:?}");

    // 切换至 GPU 主视图后应渲染 GPU 引擎名称
    panel.perf_tab.primary = PerfPrimaryGauge::Gpu;
    let full_gpu = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.set_width(356.0);
            let mut daily_mut = daily.clone();
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };
            let body = PawPanelBodyData {
                now,
                settings: &settings,
                daily: &mut daily_mut,
                pomo: Pomodoro::Idle,
                sedentary_secs: 0.0,
                weather: &weather,
                clip_svc: &clip_svc,
                recent_otps: &[],
                media: None,
                lyrics: None,
                calendar: None,
                bag: &bag,
                unreads_count: 0,
            };
            let mut out = PawFrameOutput::default();
            panel.render_tab_perf(ui, &body, &mut out);
        });
    });
    let gpu_texts: Vec<String> = full_gpu
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    assert!(gpu_texts.iter().any(|t| t == "3D"), "GPU 主视图应显示 3D 引擎标签: {gpu_texts:?}");
    assert!(gpu_texts.iter().any(|t| t == "Copy"), "GPU 主视图应显示 Copy 引擎标签: {gpu_texts:?}");
}

#[test]
fn capsule_perf_dial_width_measurement_is_positive_for_all_metrics() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let snap = PerfSnapshot {
        cpu_pct: Some(32.0),
        ram_pct: Some(58.0),
        gpu_pct: Some(15.0),
        net_up_bps: Some(128.0 * 1024.0),
        net_down_bps: Some(2.4 * 1024.0 * 1024.0),
        ..Default::default()
    };
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        ctx.fonts(|fonts| {
            let w_cpu_ram = measure_capsule_perf_width(
                fonts,
                &[PerfMetricKind::Cpu, PerfMetricKind::Ram],
                &snap,
                1.0,
            );
            let w_gpu_net = measure_capsule_perf_width(
                fonts,
                &[PerfMetricKind::Gpu, PerfMetricKind::Net],
                &snap,
                1.0,
            );
            assert!(w_cpu_ram > 60.0 && w_cpu_ram < 180.0, "w_cpu_ram={w_cpu_ram}");
            assert!(w_gpu_net > 60.0 && w_gpu_net < 180.0, "w_gpu_net={w_gpu_net}");
        });
    });
}
