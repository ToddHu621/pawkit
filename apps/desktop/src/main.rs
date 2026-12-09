#![cfg_attr(windows, windows_subsystem = "windows")]
//! 小兜 · Pawkit：真宠桌面陪伴与轻提醒客户端 —— Win32 原生透明舞台入口。

use eframe::egui;
use pawkit::app::CompanionApp;
use pawkit::care::Pomodoro;
use pawkit::config::{
    config_dir, Activity, EdgeDock, PawVisibility, Settings, SittingAction,
};
use pawkit::shell::native_stage::{
    classify_drag_edge_preview, ideal_motion_hz, is_primary_mouse_down,
    reanchor_after_desktop_drag, DragEdgePreview, MonitorWorkArea, NativeStage, StageViewport, COMPACT_STAGE_H,
    COMPACT_STAGE_W, COMPACT_X_OFFSET, WORLD_GROUND_Y,
};
use pawkit::shell::resources::ResourceMonitor;
use pawkit::shell::tray::{self, Tray, TrayEvent, TrayState};
use pawkit::shell::{diagnostics, graphics};
use pawkit::ui::stage_view::StageCommand;
use pawkit::ui::theme::app_viewport_icon;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DesktopPawGeometry {
    visibility: Option<PawVisibility>,
    panel_size_pt: Option<(i32, i32)>,
    avoid_bubble: bool,
    office_desk: bool,
    perch_extents: Option<((i32, i32), (i32, i32))>,
    carrying_perch: bool,
    bag_destination: Option<(i32, i32)>,
}

impl DesktopPawGeometry {
    fn read(app: &CompanionApp) -> Self {
        let attached = app.desktop_paw_attached();
        let panel = &app.renderer.paw_panel;
        let panel_size_pt = (attached && panel.open).then(|| {
            let size = panel.current_panel_size_pt(app.settings.stage_scale);
            (size.x.round() as i32, size.y.round() as i32)
        });
        Self {
            visibility: attached.then_some(app.settings.paw_visibility),
            panel_size_pt,
            avoid_bubble: panel_size_pt.is_some() && app.bubble.is_some(),
            office_desk: app.settings.office_mode && app.settings.edge_dock.is_none(),
            bag_destination: app.stage.bag_chase.map(|c| { let [x, y] = c.destination(); (x.round() as i32, y.round() as i32) }),
            carrying_perch: app.carrying_window_perch(),
            perch_extents: app.stage.window_perch.map(|p| {
                let (near, far) = p.travel_extents();
                (
                    (near[0].floor() as i32, near[1].floor() as i32),
                    (far[0].ceil() as i32, far[1].ceil() as i32),
                )
            }),
        }
    }
}

const DEFAULT_FRAME_BUDGET: Duration = Duration::from_nanos(16_666_667);
const IDLE_ANIM_FRAME_BUDGET: Duration = Duration::from_nanos(33_333_333);
const INTERACTIVE_BOOST_WINDOW: Duration = Duration::from_millis(550);

/// Windows 10/11 原生高精度可等待定时器：仅在走动/顺毛连续 60Hz 动画期间提供 <0.3ms 帧率节拍，
/// 不修改系统全局 `timeBeginPeriod`，静息时完全零唤醒开销。
#[cfg(windows)]
struct HighResPacer {
    timer: Option<windows::Win32::Foundation::HANDLE>,
}

#[cfg(windows)]
impl HighResPacer {
    fn new() -> Self {
        use windows::core::PCWSTR;
        use windows::Win32::System::Threading::{
            CreateWaitableTimerExW, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
        };
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
            .ok()
        };
        Self { timer }
    }

    fn sleep_exact(&self, delay: Duration) {
        if delay.is_zero() {
            return;
        }
        if let Some(h) = self.timer {
            use windows::Win32::System::Threading::{SetWaitableTimer, WaitForSingleObject};
            let due_100ns = -((delay.as_nanos() / 100).max(1) as i64);
            unsafe {
                if SetWaitableTimer(h, &due_100ns, 0, None, None, false).is_ok() {
                    let timeout_ms = (delay.as_millis() as u32).saturating_add(10);
                    let _ = WaitForSingleObject(h, timeout_ms);
                    return;
                }
            }
        }
        std::thread::sleep(delay);
    }
}

#[cfg(windows)]
impl Drop for HighResPacer {
    fn drop(&mut self) {
        if let Some(h) = self.timer.take() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

struct StageDrag {
    cursor_start_px: (i32, i32),
    window_start_px: (i32, i32),
    tracks_native_button: bool,
    monitor: MonitorWorkArea,
}

type PlacementSig = (bool, Option<EdgeDock>, bool, i32, i32, i32, i32);

struct Shell {
    app: CompanionApp,
    native: Option<NativeStage>,
    tray: Option<Tray>,
    _resource_monitor: Option<ResourceMonitor>,
    #[cfg(windows)]
    pacer: HighResPacer,
    frame_budget: Duration,
    last_hz_probe: Instant,
    last_interactive_at: Instant,
    #[cfg(windows)]
    probed_top_paw_hz: bool,
    next_frame_at: Instant,
    was_continuous: bool,
    placement_sig: Option<PlacementSig>,
    paw_sig: Option<DesktopPawGeometry>,
    corridor_sig: Option<(i32, i32)>,
    drag_anchor: Option<StageDrag>,
}

impl Shell {
    fn new(
        cc: &eframe::CreationContext<'_>,
        settings: Settings,
        open_settings_on_boot: bool,
    ) -> Result<Self, String> {
        diagnostics::graphics(cc);
        let compat_running = cc.wgpu_render_state.is_some();
        pawkit::shell::material::set_active_wgpu_target_format(
            &cc.egui_ctx,
            cc.wgpu_render_state.as_ref().map(|s| s.target_format),
        );

        #[cfg(windows)]
        eframe::set_root_viewport_scale(settings.stage_scale);

        diagnostics::startup("加载角色光流动作库与配置");
        let topmost = settings.topmost;
        let mut app = CompanionApp::new(&cc.egui_ctx, settings, compat_running)?;
        app.managed_by_shell = true;
        app.start_system_alerts();
        app.enable_office_input();
        app.start_external_plugins();
        if open_settings_on_boot {
            app.open_settings(None);
        }

        diagnostics::startup("初始化透明舞台与系统托盘");
        let native = NativeStage::new(cc, topmost);
        let ctx_tray = cc.egui_ctx.clone();
        let tray = Tray::start(
            TrayState {
                pet_name: app.settings.profile.name.clone(),
                compact_mode: app.settings.compact_mode,
                edge_docked: app.settings.edge_dock.is_some(),
                focusing: app.health.pomo != Pomodoro::Idle,
                hidden: app.user_hidden,
                autostart: app.autostart,
                paw_panel_open: app.renderer.paw_panel.open,
                game_mode: app.settings.game_mode_enabled,
                locale: app.settings.locale,
            },
            move || ctx_tray.request_repaint(),
        );
        let resource_monitor = ResourceMonitor::start(config_dir().join("diagnostics"));

        let main_hz = native.as_ref().map(|n| n.monitor_refresh_hz()).unwrap_or(60);
        #[cfg(windows)]
        let top_hz = app.top_paw_stage.monitor_refresh_hz().unwrap_or(0);
        #[cfg(not(windows))]
        let top_hz = 0;
        let init_hz = ideal_motion_hz(main_hz.max(top_hz));
        let frame_budget = Duration::from_nanos((1_000_000_000u64 / init_hz as u64).max(1));

        diagnostics::startup("运行中");
        Ok(Self {
            app,
            native,
            tray,
            _resource_monitor: resource_monitor,
            #[cfg(windows)]
            pacer: HighResPacer::new(),
            frame_budget,
            last_hz_probe: Instant::now(),
            last_interactive_at: Instant::now(),
            #[cfg(windows)]
            probed_top_paw_hz: false,
            next_frame_at: Instant::now(),
            was_continuous: false,
            placement_sig: None,
            paw_sig: None,
            corridor_sig: None,
            drag_anchor: None,
        })
    }

    fn poll_tray_events(&mut self, ctx: &egui::Context) -> bool {
        let Some(t) = &self.tray else {
            return false;
        };
        let events = t.poll();
        let now = pawkit::shell::system_clock::local_now();
        for ev in events {
            match ev {
                TrayEvent::Quit => match self.app.flush_before_exit() {
                    Ok(()) => {
                        if self.app.settings.toolbox.window_pin.restore_on_exit {
                            self.app.window_pin_svc.restore_all_managed();
                        }
                        pawkit::assist::offline_translate::unload_worker();
                        if self.app.settings.auto_install_update_on_exit {
                            let _ = self.app.install_staged_update_on_exit();
                        }
                        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                        return true;
                    }
                    Err(err) => {
                        self.app.user_hidden = false;
                        self.app.say_bubble("保存失败，小兜仍在运行", err, None, None, 8.0);
                    }
                },
                TrayEvent::OpenSettings => {
                    self.app.open_settings(None);
                    ctx.request_repaint_of(egui::ViewportId::from_hash_of(
                        "peeko_settings_book_v1",
                    ));
                }
                TrayEvent::OpenAbout => {
                    self.app.open_settings_section(
                        pawkit::ui::settings_view::SettingsSection::About,
                    );
                    ctx.request_repaint_of(egui::ViewportId::from_hash_of(
                        "peeko_settings_book_v1",
                    ));
                }
                TrayEvent::WakeShow | TrayEvent::WakeFromLaunch => {
                    let from_launch = matches!(ev, TrayEvent::WakeFromLaunch);
                    let was_hidden = self.app.user_hidden;
                    if self.app.user_hidden {
                        self.app.user_hidden = false;
                        if self.app.pure_capsule_mode {
                            self.app.pure_capsule_mode = false;
                            self.app.renderer.paw_panel.pure_capsule_mode = false;
                        }
                    }
                    #[cfg(windows)]
                    if let Some(native) = &self.native {
                        native.wake_show(self.app.settings.topmost);
                    }
                    #[cfg(not(windows))]
                    {
                        ctx.send_viewport_cmd_to(
                            egui::ViewportId::ROOT,
                            egui::ViewportCommand::Visible(true),
                        );
                        ctx.send_viewport_cmd_to(
                            egui::ViewportId::ROOT,
                            egui::ViewportCommand::Focus,
                        );
                    }
                    if self.app.settings_ui.open {
                        self.app.settings_ui.focus_requested = true;
                        ctx.request_repaint_of(egui::ViewportId::from_hash_of(
                            "peeko_settings_book_v1",
                        ));
                    } else if from_launch && !was_hidden {
                        self.app.open_settings(None);
                        ctx.request_repaint_of(egui::ViewportId::from_hash_of(
                            "peeko_settings_book_v1",
                        ));
                    }
                    ctx.request_repaint();
                }
                TrayEvent::TogglePawPanel => {
                    self.app.execute_command(now, StageCommand::TogglePawPanel);
                }
                TrayEvent::StartScreenshot => {
                    self.app.execute_command(
                        now,
                        StageCommand::StartScreenshot {
                            mode: pawkit::assist::screenshot::ScreenshotTriggerMode::Region,
                            delay_ms: 80,
                        },
                    );
                }
                TrayEvent::ToggleGameMode => {
                    self.app.execute_command(now, StageCommand::ToggleGameMode);
                }
                TrayEvent::ToggleCompactMode => {
                    self.app.user_hidden = false;
                    if self.app.settings.edge_dock.is_some() {
                        self.app.settings.edge_dock = None;
                        self.app.stage.behavior.set_edge_peek(false);
                        self.app.settings.compact_mode = true;
                        self.app.save_settings_with_feedback();
                        self.app.active_drawer = None;
                    } else {
                        self.app.execute_command(now, StageCommand::ToggleCompactMode);
                    }
                }
                TrayEvent::ToggleEdgeDock => {
                    self.app.user_hidden = false;
                    self.app.execute_command(now, StageCommand::ToggleEdgeDock);
                }
                TrayEvent::ToggleFocus => {
                    if self.app.health.pomo != Pomodoro::Idle {
                        self.app.execute_command(now, StageCommand::StopFocus);
                    } else {
                        let mins = self.app.settings.focus_default_mins;
                        self.app
                            .execute_command(now, StageCommand::StartFocus(mins));
                    }
                }
                TrayEvent::RecordDrink => {
                    self.app.execute_command(now, StageCommand::DrinkWater);
                }
                TrayEvent::TriggerStroll => {
                    self.app.user_hidden = false;
                    self.app
                        .execute_command(now, StageCommand::RequestActivity(Activity::Stroll));
                }
                TrayEvent::TriggerStretch => {
                    self.app.user_hidden = false;
                    self.app.execute_command(now, StageCommand::RequestStretch);
                }
                TrayEvent::TriggerWave => {
                    self.app.user_hidden = false;
                    self.app.execute_command(
                        now,
                        StageCommand::RequestSittingAction(SittingAction::PetHead),
                    );
                }
                TrayEvent::GenerateShareCard => {
                    self.app
                        .execute_command(now, StageCommand::GenerateShareCard);
                }
                TrayEvent::ResetPosition => {
                    self.app.user_hidden = false;
                    self.app.settings.full_pos = None;
                    self.app.settings.compact_pos = None;
                    self.app.settings.edge_dock = None;
                    self.app.settings.edge_dock_anchor_px = None;
                    self.app.stage.behavior.set_edge_peek(false);
                    self.app.stage.behavior.relocate_stationary_x(620.0);
                    self.app.save_settings_with_feedback();
                    self.app.want_reset_pos = true;
                }
                TrayEvent::ToggleHidden => {
                    self.app.user_hidden = !self.app.user_hidden;
                    if self.app.user_hidden {
                        self.app.active_drawer = None;
                    }
                }
                TrayEvent::ToggleAutostart => {
                    let want = !self.app.autostart;
                    if tray::set_autostart(want).is_ok() {
                        self.app.autostart = want;
                        self.app.say_bubble(
                            if want {
                                "已开启开机自启"
                            } else {
                                "已关闭开机自启"
                            },
                            "",
                            None,
                            None,
                            4.0,
                        );
                    }
                }
            }
        }
        t.sync(TrayState {
            pet_name: self.app.settings.profile.name.clone(),
            compact_mode: self.app.settings.compact_mode,
            edge_docked: self.app.settings.edge_dock.is_some(),
            focusing: self.app.health.pomo != Pomodoro::Idle,
            hidden: self.app.user_hidden,
            autostart: self.app.autostart,
            paw_panel_open: self.app.renderer.paw_panel.open,
            game_mode: self.app.settings.game_mode_enabled,
            locale: self.app.settings.locale,
        });
        false
    }
}

impl eframe::App for Shell {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let frame_started = Instant::now();
        let interactive_now = self.drag_anchor.is_some()
            || self.app.paw_gesture.is_active_floating()
            || self.app.stage.bag_chase.is_some()
            || (!self.app.main_fullscreen_hidden && self.app.stage.window_perch.is_some())
            || self.app.stage.behavior.current == Activity::Stroll
            || ctx.input(|i| {
                i.pointer.any_down()
                    || i.pointer.delta().length_sq() > 0.25
                    || i.raw_scroll_delta.length_sq() > 0.25
            });
        if interactive_now {
            self.last_interactive_at = frame_started;
        }
        let high_refresh_active =
            self.last_interactive_at.elapsed() <= INTERACTIVE_BOOST_WINDOW;

        #[cfg(windows)]
        {
            let top_paw_ready = self.app.top_paw_stage.has_hwnd();
            if !top_paw_ready {
                self.probed_top_paw_hz = false;
            }
            if self.last_hz_probe.elapsed() >= Duration::from_millis(1500)
                || (top_paw_ready && !self.probed_top_paw_hz)
            {
                self.last_hz_probe = Instant::now();
                let main_hz = self
                    .native
                    .as_ref()
                    .map(|n| n.monitor_refresh_hz())
                    .unwrap_or(0);
                let top_hz = self.app.top_paw_stage.monitor_refresh_hz().unwrap_or(0);
                if top_hz > 0 {
                    self.probed_top_paw_hz = true;
                }
                let raw_hz = main_hz.max(top_hz);
                if raw_hz > 0 {
                    let hz = ideal_motion_hz(raw_hz);
                    self.frame_budget =
                        Duration::from_nanos((1_000_000_000u64 / hz as u64).max(1));
                } else {
                    self.frame_budget = DEFAULT_FRAME_BUDGET;
                }
            }
            // 动静分频节拍：交互/动画态严格按显示器真实刷新率（60/120/144/240Hz）推进；
            // 无交互被动动画（如收起态跑马灯歌词/轻呼吸）自动节流至 ~30fps 以降低核显与分层窗口负载。
            let active_budget = if high_refresh_active {
                self.frame_budget
            } else {
                self.frame_budget.max(IDLE_ANIM_FRAME_BUDGET)
            };
            if self.was_continuous {
                let now = Instant::now();
                if self.next_frame_at > now {
                    self.pacer.sleep_exact(self.next_frame_at - now);
                }
                let after = Instant::now();
                self.next_frame_at += active_budget;
                if self.next_frame_at < after
                    || self.next_frame_at > after + active_budget * 2
                {
                    self.next_frame_at = after + active_budget;
                }
            } else {
                self.next_frame_at = Instant::now() + active_budget;
            }
        }

        if self.poll_tray_events(ctx) {
            return;
        }
        if self.app.refresh_monitor_work_areas() {
            self.placement_sig = None;
            // The window's display is authoritative when the taskbar/DPI/monitor layout changes.
            self.app.last_work_area_px = self.native.as_ref()
                .and_then(|native| native.work_area_for_point_or_window(None));
        }

        let ppp = ctx.pixels_per_point();
        if self.app.want_quick_dock_anchor {
            self.app.want_quick_dock_anchor = false;
            if let (Some(dock), Some(native)) = (self.app.settings.edge_dock, &self.native) {
                self.app.settings.edge_dock_anchor_px = native.anchor_for_quick_dock(dock, ppp);
                self.app.save_settings_with_feedback();
            }
        }

        let docked = self.app.settings.edge_dock;
        let compact = self.app.settings.compact_mode;
        let has_drawer = self.app.peek_drawer_expanded();
        let desktop_expanded = self.app.wants_expanded_viewport();
        let expanded = if docked.is_some() {
            has_drawer
        } else {
            desktop_expanded
        };
        let media_playing = self.app.media_svc.is_playing();
        let cur_paw_sig = DesktopPawGeometry::read(&self.app);

        let anchor_q = self
            .app
            .settings
            .edge_dock_anchor_px
            .map(|[x, y]| (x.round() as i32, y.round() as i32))
            .unwrap_or((i32::MIN, i32::MIN));
        let cur_sig = (
            compact,
            docked,
            expanded,
            anchor_q.0,
            anchor_q.1,
            (self.app.settings.stage_scale * 100.0).round() as i32,
            (ppp * 100.0).round() as i32,
        );
        let cur_corridor_sig = if docked.is_some() {
            (i32::MIN, i32::MIN)
        } else if let Some((lo, hi)) = self.app.walk_corridor_world {
            (lo.round() as i32, hi.round() as i32)
        } else {
            let bx = self.app.stage.behavior.x.round() as i32;
            (bx, bx)
        };
        let mut force_immediate_repaint = false;

        // 当模式、停靠边、抽屉/猫爪面板开合、行走走廊、缩放或屏幕 DPI 变化，或者点击了「回到右下角」时于帧首同步窗口与 viewport
        if self.drag_anchor.is_none()
            && (self.placement_sig != Some(cur_sig)
                || self.paw_sig != Some(cur_paw_sig)
                || self.corridor_sig != Some(cur_corridor_sig)
                || self.app.want_reset_pos)
        {
            self.app.want_reset_pos = false;
            if let Some(native) = &mut self.native {
                if let Some(dock) = docked {
                    let vp = StageViewport::for_peek_at_scale(has_drawer, self.app.settings.stage_scale);
                    self.app.renderer.viewport = Some(vp);
                    self.app.viewport_expanded = has_drawer;
                    if let Some((resolved, along_pt)) = native.place_edge_docked(
                        dock,
                        vp.width,
                        vp.height,
                        ppp,
                        self.app.settings.edge_dock_anchor_px,
                    ) {
                        self.app.renderer.peek_along_pt = Some(along_pt);
                        self.app.settings.edge_dock_anchor_px = Some(resolved);
                    }
                    force_immediate_repaint = true;
                } else {
                    let saved = if compact {
                        self.app.settings.compact_pos
                    } else {
                        self.app.settings.full_pos
                    };
                    let extra_bounds = self.app.desktop_paw_extra_bounds(media_playing, ppp);
                    let span = self.app.pet_excursion_screen_span();
                    if let Some((resolved_origin, vp, wa, size_changed)) = native
                        .sync_desktop_viewport_with_extra(
                            self.app.stage.behavior.x as f32,
                            compact,
                            self.app.settings.stage_scale,
                            desktop_expanded,
                            extra_bounds,
                            ppp,
                            span.map(|(origin, _)| origin).or(saved),
                            span.map(|(_, area)| area).or(self.app.last_work_area_px),
                            cur_paw_sig.carrying_perch,
                        )
                    {
                        self.app.renderer.viewport = Some(vp);
                        self.app.viewport_expanded = desktop_expanded;
                        if span.is_none() {
                            self.app.last_work_area_px = Some(wa);
                        }
                        if compact && self.app.settings.compact_pos.is_none() {
                            self.app.settings.compact_pos = Some(resolved_origin);
                        } else if !compact && self.app.settings.full_pos.is_none() {
                            self.app.settings.full_pos = Some(resolved_origin);
                        }
                        if size_changed {
                            force_immediate_repaint = true;
                        }
                    }
                }
            }
            let post_q = self
                .app
                .settings
                .edge_dock_anchor_px
                .map(|[x, y]| (x.round() as i32, y.round() as i32))
                .unwrap_or((i32::MIN, i32::MIN));
            self.placement_sig = Some((
                compact,
                docked,
                expanded,
                post_q.0,
                post_q.1,
                cur_sig.5,
                cur_sig.6,
            ));
            self.paw_sig = Some(cur_paw_sig);
            self.corridor_sig = Some(cur_corridor_sig);
        }

        let (cursor_in_win, stage_origin_px) = self.native.as_ref()
            .and_then(|native| native.cursor_and_stage_origin(ppp))
            .map_or((None, None), |(cursor, origin)| (Some(cursor), Some(origin)));
        self.app.desktop_window_pos_px = stage_origin_px;
        let dragging_before = self.drag_anchor.is_some();
        self.app.renderer.native_drag_button_down = self.drag_anchor.as_ref()
            .filter(|drag| drag.tracks_native_button)
            .map(|_| is_primary_mouse_down());

        pawkit::ui::theme::set_live_glass_blur(
            ctx,
            self.native.as_ref().is_some_and(|n| n.has_live_glass_blur()),
        );
        let (stage_out, repaint_after) =
            self.app.update_frame(ctx, cursor_in_win, dragging_before);
        #[cfg(windows)]
        eframe::set_root_viewport_scale(self.app.settings.stage_scale);
        let (rendered_w, rendered_h) = self
            .app
            .renderer
            .viewport
            .map(|v| (v.width, v.height))
            .unwrap_or((COMPACT_STAGE_W, COMPACT_STAGE_H));

        // 处理按住进宝或道具平滑拖动整座舞台窗口（含拖到左/右/底边自动贴边探头、沿边滑动、往外拉出唤回与松手紧贴边缘落座）
        if let Some(native) = &mut self.native {
            let compact_after = self.app.settings.compact_mode;
            let docked_after = self.app.settings.edge_dock;
            let has_drawer_after = self.app.peek_drawer_expanded();
            let desktop_expanded_after = self.app.wants_expanded_viewport();
            let expanded_after = if docked_after.is_some() {
                has_drawer_after
            } else {
                desktop_expanded_after
            };
            let media_playing_after = self.app.media_svc.is_playing();
            let paw_sig_after = DesktopPawGeometry::read(&self.app);
            let corridor_sig_after = if docked_after.is_some() {
                (i32::MIN, i32::MIN)
            } else if let Some((lo, hi)) = self.app.walk_corridor_world {
                (lo.round() as i32, hi.round() as i32)
            } else {
                let bx = self.app.stage.behavior.x.round() as i32;
                (bx, bx)
            };

            if stage_out.drag_started_this_frame {
                if let (Some(c_px), Some(w_px)) = (native.cursor_screen_px(), native.window_pos_px())
                {
                    let start = docked_after.and(self.app.settings.edge_dock_anchor_px)
                        .map_or(c_px, |[x, y]| (x.round() as i32, y.round() as i32));
                    let area = native.work_area_for_point_or_window(Some(start));
                    self.drag_anchor = Some(StageDrag {
                        monitor: self.app.pet_drag_monitor(start, area, None),
                        cursor_start_px: c_px,
                        window_start_px: w_px,
                        tracks_native_button: is_primary_mouse_down(),
                    });
                }
            }
            let cursor_now = (stage_out.dragging_window || stage_out.drag_ended_this_frame)
                .then(|| native.cursor_screen_px())
                .flatten();
            let mut carry_drop = None;
            if let Some(cursor) = cursor_now {
                if let Some(drag) = &mut self.drag_anchor {
                    let area = native.work_area_for_point_or_window(Some(cursor));
                    drag.monitor = self.app.pet_drag_monitor(cursor, area, Some(drag.monitor));
                }
                if let Some(pose) = stage_out.edge_carry {
                    let origin = pose.window_origin(cursor, ppp);
                    native.move_to_px(origin.0, origin.1);
                    carry_drop = Some((pose, origin));
                } else if let Some(drag) = &self.drag_anchor {
                    let (cx0, cy0) = drag.cursor_start_px;
                    let (wx0, wy0) = drag.window_start_px;
                    native.move_to_px(wx0 + cursor.0 - cx0, wy0 + cursor.1 - cy0);
                }
            }
            if stage_out.drag_ended_this_frame {
                let drag = self.drag_anchor.take();
                let monitor = drag.map(|d| d.monitor).or_else(|| cursor_now.map(|cursor| {
                    let area = native.work_area_for_point_or_window(Some(cursor));
                    self.app.pet_drag_monitor(cursor, area, None)
                }));
                let work_area = monitor.map(|m| m.work_area).or(self.app.last_work_area_px)
                    .unwrap_or((0, 0, 1920, 1040));
                let dock_point = cursor_now.zip(monitor).map(|(cursor, m)| m.interior_point(cursor));
                let preview = dock_point.zip(monitor).and_then(|(cursor, m)| {
                    classify_drag_edge_preview(
                        cursor,
                        work_area,
                        m.display_scale(),
                        self.app.settings.edge_dock,
                        self.app.settings.auto_edge_dock_on_drag,
                    )
                });

                match (self.app.settings.edge_dock, preview) {
                    (_, Some(DragEdgePreview::Dock(edge))) => {
                        // 从桌面拖进边缘：保留原桌面虚拟世界原点 `compact_pos / full_pos`，唤回时精准回到原工位
                        self.app.settings.edge_dock = Some(edge);
                        self.app.settings.last_edge_dock = edge;
                        self.app.settings.edge_dock_anchor_px =
                            dock_point.map(|(cx, cy)| [cx as f32, cy as f32]);
                        self.app.stage.behavior.set_edge_peek(true);
                        let vp = StageViewport::for_peek_at_scale(has_drawer_after, self.app.settings.stage_scale);
                        self.app.renderer.viewport = Some(vp);
                        if let Some((resolved, along_pt)) = native.place_edge_docked(
                            edge,
                            vp.width,
                            vp.height,
                            ppp,
                            self.app.settings.edge_dock_anchor_px,
                        ) {
                            self.app.renderer.peek_along_pt = Some(along_pt);
                            self.app.settings.edge_dock_anchor_px = Some(resolved);
                        }
                        self.placement_sig = None;
                        force_immediate_repaint = true;
                        self.app.save_settings_with_feedback();
                    }
                    (Some(_), Some(DragEdgePreview::UndockToDesktop)) => {
                        // Keep the visible carry pose in place when dropping onto the desktop.
                        self.app.settings.edge_dock = None;
                        self.app.stage.behavior.set_edge_peek(false);
                        if let Some((pose, origin)) = carry_drop {
                            self.app.last_work_area_px = Some(work_area);
                            let cat_x = self.app.stage.behavior.x as f32;
                            let vp = pose.drop_viewport(cat_x, compact_after, rendered_w, rendered_h);
                            let (new_origin, relocated_x) = reanchor_after_desktop_drag(
                                origin,
                                vp,
                                cat_x,
                                compact_after,
                                self.app.can_relocate_stationary_x(),
                                ppp,
                                work_area,
                            );
                            if let Some(nx) = relocated_x {
                                self.app.stage.behavior.relocate_stationary_x(nx);
                            }
                            if compact_after {
                                self.app.settings.compact_pos = Some(new_origin);
                            } else {
                                self.app.settings.full_pos = Some(new_origin);
                            }
                        }
                        self.placement_sig = None;
                        force_immediate_repaint = true;
                        self.app.save_settings_with_feedback();
                    }
                    (Some(cur_edge), None) => {
                        // 沿当前停靠边缘上下/左右滑动微调位置，松手后自动贴齐边框
                        if let Some((cx, cy)) = dock_point {
                            self.app.settings.edge_dock_anchor_px = Some([cx as f32, cy as f32]);
                        }
                        let vp = StageViewport::for_peek_at_scale(has_drawer_after, self.app.settings.stage_scale);
                        self.app.renderer.viewport = Some(vp);
                        if let Some((resolved, along_pt)) = native.place_edge_docked(
                            cur_edge,
                            vp.width,
                            vp.height,
                            ppp,
                            self.app.settings.edge_dock_anchor_px,
                        ) {
                            self.app.renderer.peek_along_pt = Some(along_pt);
                            self.app.settings.edge_dock_anchor_px = Some(resolved);
                        }
                        self.placement_sig = None;
                        self.app.save_settings_with_feedback();
                    }
                    (None, _) => {
                        if let Some((wx, wy)) = native.window_pos_px() {
                            let mut drag_vp = self.app.renderer.viewport.unwrap_or_else(|| {
                                StageViewport::for_desktop(
                                    self.app.stage.behavior.x as f32,
                                    compact_after,
                                    self.app.settings.stage_scale,
                                    desktop_expanded_after,
                                )
                            });
                            let base_ox = if compact_after { COMPACT_X_OFFSET } else { 0.0 };
                            let carry = self.app.take_perch_drag_offset();
                            drag_vp.cam_x -= carry[0];
                            drag_vp.cam_y -= carry[1];
                            let cat_screen_pt = (
                                wx + ((self.app.stage.behavior.x as f32 + base_ox - drag_vp.cam_x)
                                    * ppp)
                                    .round() as i32,
                                wy + ((WORLD_GROUND_Y - 70.0 - drag_vp.cam_y) * ppp).round() as i32,
                            );
                            let wa = native
                                .work_area_for_point_or_window(Some(cat_screen_pt))
                                .unwrap_or((0, 0, 1920, 1040));
                            let (new_origin, relocated_x) = reanchor_after_desktop_drag(
                                (wx, wy),
                                drag_vp,
                                self.app.stage.behavior.x as f32,
                                compact_after,
                                self.app.can_relocate_stationary_x(),
                                ppp,
                                wa,
                            );
                            if let Some(nx) = relocated_x {
                                self.app.stage.behavior.relocate_stationary_x(nx);
                            }
                            if compact_after {
                                self.app.settings.compact_pos = Some(new_origin);
                            } else {
                                self.app.settings.full_pos = Some(new_origin);
                            }
                            self.app.save_settings_with_feedback();
                            let extra_after =
                                self.app.desktop_paw_extra_bounds(media_playing_after, ppp);
                            if let Some((_, vp, wa2, _)) = native.sync_desktop_viewport_with_extra(
                                self.app.stage.behavior.x as f32,
                                compact_after,
                                self.app.settings.stage_scale,
                                desktop_expanded_after,
                                extra_after,
                                ppp,
                                Some(new_origin),
                                Some(wa),
                                false,
                            ) {
                                self.app.renderer.viewport = Some(vp);
                                self.app.viewport_expanded = desktop_expanded_after;
                                self.app.last_work_area_px = Some(wa2);
                            }
                            self.placement_sig = None;
                            self.paw_sig = None;
                            self.corridor_sig = None;
                            force_immediate_repaint = true;
                        }
                    }
                }
            } else if !stage_out.dragging_window {
                let scale_after = (self.app.settings.stage_scale * 100.0).round() as i32;
                if compact_after != compact
                    || docked_after != docked
                    || expanded_after != expanded
                    || scale_after != cur_sig.5
                    || paw_sig_after != cur_paw_sig
                    || corridor_sig_after != cur_corridor_sig
                    || self.app.want_reset_pos
                {
                    // 本帧状态/缩放/行走走廊/抽屉/猫爪面板或气泡卡片变化：不在 SwapBuffers 前改窗，留到下一帧帧首统一同步 HWND 与 viewport，消除抖动
                    force_immediate_repaint = true;
                }
            }

            let effective_hidden = native.sync_frame(
                stage_out.hit_snapshot,
                stage_out.editing_text,
                self.app.settings.topmost,
                self.app.settings.hide_in_fullscreen,
                self.app.user_hidden,
                self.drag_anchor.is_some() || stage_out.dragging_window,
            );
            self.app.main_fullscreen_hidden = effective_hidden && !self.app.user_hidden;
            let final_repaint = if self.app.main_fullscreen_hidden {
                if self.app.top_paw_animating {
                    Duration::ZERO
                } else {
                    Duration::from_millis(1000)
                }
            } else if force_immediate_repaint {
                Duration::ZERO
            } else {
                repaint_after
            };
            self.schedule_next_frame(ctx, final_repaint);
        } else {
            self.schedule_next_frame(ctx, repaint_after);
        }
        let elapsed_ms = frame_started.elapsed().as_secs_f32() * 1000.0;
        if elapsed_ms >= 40.0 {
            diagnostics::record_slow_frame(
                elapsed_ms,
                &format!(
                    "interactive={} continuous={} top_anim={} panel_open={}",
                    high_refresh_active,
                    self.was_continuous,
                    self.app.top_paw_animating,
                    self.app.renderer.paw_panel.open
                ),
            );
        }
    }
}

impl Shell {
    fn schedule_next_frame(&mut self, ctx: &egui::Context, interval: Duration) {
        if interval.is_zero() {
            self.was_continuous = true;
            ctx.request_repaint();
            #[cfg(windows)]
            if self.app.top_paw_stage.has_hwnd() && self.app.top_paw_animating {
                ctx.request_repaint_of(egui::ViewportId::from_hash_of("peeko_top_paw_v1"));
            }
        } else {
            self.was_continuous = false;
            let predicted = ctx.input(|i| Duration::from_secs_f32(i.predicted_dt));
            ctx.request_repaint_after(interval.saturating_add(predicted));
        }
    }
}

fn parse_ai_hook_source_arg() -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--ai-hook" {
            return Some(args.next().unwrap_or_default());
        }
        if let Some(rest) = arg.strip_prefix("--ai-hook=") {
            return Some(rest.to_string());
        }
    }
    None
}

fn hook_noop_stdout_bytes(source: &str) -> Option<&'static [u8]> {
    match source.trim().to_ascii_lowercase().as_str() {
        "cursor" | "cursor_agent" | "cursor-agent" => Some(b"{\"continue\":true}\n"),
        "gemini" | "gemini_cli" | "gemini-cli" => Some(b"{}\n"),
        _ => None,
    }
}

fn write_hook_noop_stdout(source: &str, mut writer: impl std::io::Write) {
    if let Some(bytes) = hook_noop_stdout_bytes(source) {
        let _ = writer.write_all(bytes);
        let _ = writer.flush();
    }
}

fn emit_hook_noop_stdout(source: &str) {
    let stdout = std::io::stdout();
    write_hook_noop_stdout(source, stdout.lock());
}

/// 极速 fail-open 外部 AI Hook 转发子命令（`pawkit.exe --ai-hook <source>`）：
/// - 对要求 JSON stdout 的宿主（Cursor 输出 `{"continue":true}\n`、Gemini CLI 输出 `{}\n`）在所有退出路径输出合规响应，其余宿主保持 0 字节透传；
/// - 绝不输出任何 stderr，绝不阻塞或返回非零退出码；
/// - 设置 `PAWKIT_SKIP_HOOKS=1` 或 `true` 时立即放行退出；
/// - 最多读取 256 KiB stdin，归一化后通过本地回环短超时转发给运行中的小兜主进程。
fn run_ai_hook_cli(source: &str) {
    use std::io::{Read, Write};
    use std::net::{Shutdown, SocketAddr, TcpStream};

    if let Ok(skip) = std::env::var("PAWKIT_SKIP_HOOKS") {
        let t = skip.trim();
        if t == "1" || t.eq_ignore_ascii_case("true") {
            emit_hook_noop_stdout(source);
            return;
        }
    }

    let raw = {
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("pawkit-hook-stdin".into())
            .spawn(move || {
                let mut buf = String::new();
                let stdin = std::io::stdin();
                let _ = stdin.lock().take(256 * 1024).read_to_string(&mut buf);
                let _ = tx.send(buf);
            });
        match rx.recv_timeout(Duration::from_millis(800)) {
            Ok(buf) => buf,
            Err(_) => {
                emit_hook_noop_stdout(source);
                std::process::exit(0);
            }
        }
    };
    if raw.trim().is_empty() {
        emit_hook_noop_stdout(source);
        return;
    }

    let Some(fwd) = pawkit::assist::ai_sessions::normalize_external_hook_payload(source, &raw)
    else {
        emit_hook_noop_stdout(source);
        return;
    };
    let Some((port, token)) = pawkit::shell::notice_server::read_hook_bridge_endpoint() else {
        emit_hook_noop_stdout(source);
        return;
    };
    let Some(frame) = pawkit::shell::notice_server::format_ai_hook_forward_frame(&token, &fwd)
    else {
        emit_hook_noop_stdout(source);
        return;
    };

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(250)) else {
        emit_hook_noop_stdout(source);
        return;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
    if stream.write_all(&frame).is_ok() {
        let _ = stream.flush();
        let _ = stream.shutdown(Shutdown::Write);
        let mut ack = [0u8; 64];
        let _ = stream.read(&mut ack);
    }
    emit_hook_noop_stdout(source);
}

fn main() {
    if let Some(source) = parse_ai_hook_source_arg() {
        run_ai_hook_cli(&source);
        return;
    }

    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::{
            SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX,
        };
        let _ = SetErrorMode(
            SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX,
        );
    }
    diagnostics::wait_for_previous_instance();
    let Some(_instance) = tray::acquire_single_instance_or_wake() else {
        return;
    };
    diagnostics::install();
    let _ = pawkit::shell::notice_mcp::sync_pawkit_ctl_to_stable_bin();

    diagnostics::startup("读取小兜配置");
    let (mut settings, is_first_run) = Settings::load_with_first_run();
    let _ = diagnostics::apply_pending_fallback(&mut settings);
    let open_settings_on_boot = is_first_run || std::env::args().any(|a| a == "--settings");

    let init_vp = if settings.edge_dock.is_some() {
        StageViewport::for_peek(false)
    } else {
        let init_bx = if settings.compact_mode { 140.0 } else { 340.0 };
        StageViewport::for_desktop(init_bx, settings.compact_mode, settings.stage_scale, false)
    };
    let (init_w, init_h) = (init_vp.width, init_vp.height);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("小兜 · Pawkit")
        .with_decorations(false)
        .with_transparent(true)
        .with_window_level(if settings.topmost {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        })
        .with_taskbar(false)
        .with_inner_size([init_w, init_h]);
    if let Some(icon) = app_viewport_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        multisampling: 0,
        vsync: !cfg!(windows),
        ..Default::default()
    };

    let prefer_compat = settings.render_compat;
    let prefer_vulkan = settings.render_prefer_vulkan;
    let run_result = graphics::run_with_vulkan_pref(options, prefer_compat, prefer_vulkan, |opts| {
        let s = settings.clone();
        eframe::run_native(
            "小兜 · Pawkit",
            opts,
            Box::new(move |cc| {
                let shell = Shell::new(cc, s, open_settings_on_boot)
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
                Ok(Box::new(shell))
            }),
        )
    });

    if let Err(err) = run_result {
        diagnostics::report("小兜启动失败", &err.to_string());
    }
}

#[cfg(test)]
mod hook_stdout_tests {
    use super::{hook_noop_stdout_bytes, write_hook_noop_stdout};

    #[test]
    fn cursor_and_gemini_emit_required_json_while_other_providers_stay_silent() {
        for cursor_alias in ["cursor", "cursor_agent", "cursor-agent", "Cursor"] {
            let mut out = Vec::new();
            write_hook_noop_stdout(cursor_alias, &mut out);
            assert_eq!(out, b"{\"continue\":true}\n", "alias={cursor_alias}");
            let parsed: serde_json::Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(parsed["continue"], true);
        }

        for gemini_alias in ["gemini", "gemini_cli", "gemini-cli", "Gemini"] {
            let mut out = Vec::new();
            write_hook_noop_stdout(gemini_alias, &mut out);
            assert_eq!(out, b"{}\n", "alias={gemini_alias}");
            let parsed: serde_json::Value = serde_json::from_slice(&out).unwrap();
            assert!(parsed.is_object());
        }

        for passthrough in [
            "claude",
            "claude_code",
            "codex",
            "workbuddy",
            "codebuddy",
            "windsurf",
            "qwen",
            "antigravity",
        ] {
            assert!(hook_noop_stdout_bytes(passthrough).is_none());
            let mut out = Vec::new();
            write_hook_noop_stdout(passthrough, &mut out);
            assert!(out.is_empty(), "expected 0-byte stdout for {passthrough}");
        }
    }
}
