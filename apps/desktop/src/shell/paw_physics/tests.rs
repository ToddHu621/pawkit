use super::*;

fn sample_monitor(w: i32, h: i32) -> MonitorWorkArea {
    MonitorWorkArea {
        index: 0,
        work_area: (0, 0, w, h),
        scale_factor_x100: 100,
        primary: true,
    }
}

#[test]
fn quick_tap_and_fast_drag_never_misfire_launch() {
    let mon = sample_monitor(1920, 1040);
    let t0 = Instant::now();
    let mut gs = PawGestureState::default();

    // 1. 短击（位移 < 7pt 且 < 350ms）-> Toggle Panel
    gs.begin_press((800, 900), (800, 900), PawAnchorMode::BesideCat, mon, t0);
    let out = gs.tick(
        t0 + std::time::Duration::from_millis(120),
        0.016,
        Some((802, 901)),
        false,
        false,
        &[mon],
        Some((650, 900)),
        true,
    );
    assert_eq!(out, GestureOutcome::ClickedTogglePanel);
    assert!(gs.is_idle());

    // 2. 立即拖动到顶部（不管多快）-> Direct Drag -> TopFixed，绝不误射
    gs.begin_press((800, 900), (800, 900), PawAnchorMode::BesideCat, mon, t0);
    let out1 = gs.tick(
        t0 + std::time::Duration::from_millis(25),
        0.016,
        Some((800, 880)),
        true,
        false,
        &[mon],
        Some((650, 900)),
        true,
    );
    assert_eq!(out1, GestureOutcome::EnteredDrag);
    let out2 = gs.tick(
        t0 + std::time::Duration::from_millis(50),
        0.016,
        Some((960, 18)),
        false,
        false,
        &[mon],
        Some((650, 900)),
        true,
    );
    assert!(matches!(
        out2,
        GestureOutcome::Settled {
            mode: PawAnchorMode::TopFixed,
            ..
        }
    ));
}

#[test]
fn long_press_aiming_reaches_top_from_bottom_and_trajectory_matches_flight() {
    let mon = sample_monitor(1920, 1040);
    let bounds = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
    let anchor = Pos2::new(1400.0, 960.0);
    // 即使靠近底边仅拉开少量纵向距离并抵边蓄力，也能向顶栏有效发射
    let pull = Pos2::new(1360.0, 1018.0);
    let (vel, power) =
        compute_aim_launch_vector(anchor, pull, bounds, EDGE_CHARGE_FULL_SECS).unwrap();
    assert!(power >= 0.99);
    assert!(vel.y < -900.0);

    // 即使从底边或远距离直线发射，也应沿着直线/反弹抵达顶边固定
    let mut p_real = pull;
    let mut v_real = vel;
    let predicted = predict_trajectory_points(p_real, v_real, bounds, 64);
    assert!(!predicted.is_empty());

    let mut bounces = 0;
    let mut elapsed = 0.0;
    let mut snapped_top = false;
    for _ in 0..300 {
        match step_flight_euler(
            &mut p_real,
            &mut v_real,
            bounds,
            1.0 / 60.0,
            &mut bounces,
            &mut elapsed,
        ) {
            FlightStepEvent::SnappedTop { .. } => {
                snapped_top = true;
                break;
            }
            FlightStepEvent::SettledFreeStay => break,
            _ => {}
        }
    }
    assert!(snapped_top, "底边蓄力后应能成功到达顶部并吸顶固定");
}

#[test]
fn slingshot_corner_hit_prioritizes_top_snap_and_weak_shot_settles_safely() {
    let mon = sample_monitor(1280, 720);
    let bounds = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);

    // 角落同时超出左边界与顶边界 -> 顶部吸附优先
    let mut pos = Pos2::new(12.0, bounds.top_snap_y - 2.0);
    let mut vel = Vec2::new(-500.0, -400.0);
    let mut b = 0;
    let mut t = 0.0;
    let ev = step_flight_euler(&mut pos, &mut vel, bounds, 1.0 / 60.0, &mut b, &mut t);
    assert!(matches!(ev, FlightStepEvent::SnappedTop { .. }));

    // 低初速度横向发射 -> 墙壁反弹 + 衰减停在可见工作区内
    let mut p2 = Pos2::new(640.0, 400.0);
    let mut v2 = Vec2::new(420.0, -120.0);
    let mut b2 = 0;
    let mut t2 = 0.0;
    let mut settled = false;
    for _ in 0..600 {
        let e = step_flight_euler(&mut p2, &mut v2, bounds, 1.0 / 60.0, &mut b2, &mut t2);
        if matches!(e, FlightStepEvent::SettledFreeStay) {
            settled = true;
            break;
        }
    }
    assert!(settled);
    assert!(p2.x >= bounds.min_x && p2.x <= bounds.max_x);
    assert!(p2.y >= bounds.min_y && p2.y <= bounds.max_y);
}

#[test]
fn secondary_drag_slingshot_and_magnetic_top_rail_work_cleanly() {
    let mon = MonitorWorkArea {
        index: 1,
        work_area: (-2560, -232, 0, 1200),
        scale_factor_x100: 150,
        primary: false,
    };
    let t0 = Instant::now();
    let mut gs = PawGestureState::default();

    // 1. 右键立即拖拉（零等待）直接进入弹弓瞄准，松手发射并命中顶边固定
    gs.begin_press_button(
        (-1200, 700),
        (-1200, 700),
        PawAnchorMode::FreeStay,
        mon,
        PawPressKind::Secondary,
        t0,
    );
    let aim_out = gs.tick_buttons(
        t0 + std::time::Duration::from_millis(16),
        0.016,
        Some((-1200, 880)),
        false,
        true,
        false,
        &[mon],
        None,
        false,
    );
    assert_eq!(aim_out, GestureOutcome::EnteredAiming);
    let launch_out = gs.tick_buttons(
        t0 + std::time::Duration::from_millis(32),
        0.016,
        Some((-1200, 880)),
        false,
        false,
        false,
        &[mon],
        None,
        false,
    );
    assert_eq!(launch_out, GestureOutcome::Launched);
    let _ = gs.tick_buttons(
        t0 + std::time::Duration::from_millis(48),
        0.016,
        Some((-1200, 880)),
        false,
        false,
        false,
        &[mon],
        None,
        false,
    );
    assert!(
        gs.sphere_spin_rad() > 0.0,
        "百宝球发射飞行期间应产生连续转动角: spin={}",
        gs.sphere_spin_rad()
    );

    // 3. 右键短按不拖动 -> 返回右键快捷菜单事件
    let mut gs_menu = PawGestureState::default();
    gs_menu.begin_press_button(
        (-1200, 700),
        (-1200, 700),
        PawAnchorMode::FreeStay,
        mon,
        PawPressKind::Secondary,
        t0,
    );
    let menu_out = gs_menu.tick_buttons(
        t0 + std::time::Duration::from_millis(80),
        0.016,
        Some((-1199, 701)),
        false,
        false,
        false,
        &[mon],
        None,
        false,
    );
    assert_eq!(menu_out, GestureOutcome::ClickedContextMenu);

    // 2. 顶部固定模式下水平拖动磁吸在顶轨，下拉超过阈值后脱离为自由停驻
    let mut gs_top = PawGestureState::default();
    gs_top.begin_press((-1200, -196), (-1200, -196), PawAnchorMode::TopFixed, mon, t0);
    let d0 = gs_top.tick(
        t0 + std::time::Duration::from_millis(20),
        0.016,
        Some((-1120, -170)),
        true,
        false,
        &[mon],
        None,
        false,
    );
    assert_eq!(d0, GestureOutcome::EnteredDrag);
    assert_eq!(
        gs_top.drag_status_hint(None, false),
        Some("沿顶边固定 · 向下拖出脱离")
    );
    let settle_top = gs_top.tick(
        t0 + std::time::Duration::from_millis(40),
        0.016,
        Some((-1080, -165)),
        false,
        false,
        &[mon],
        None,
        false,
    );
    assert!(matches!(
        settle_top,
        GestureOutcome::Settled {
            mode: PawAnchorMode::TopFixed,
            monitor_index: 1,
            ..
        }
    ));
}

#[test]
fn drag_into_bottom_taskbar_snaps_and_drag_up_unsnaps() {
    let primary = MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1032),
        scale_factor_x100: 100,
        primary: true,
    };
    let t0 = Instant::now();

    // 1. 从自由停驻直接拖到底部任务栏区域 -> 预览胶囊并落定为 PawAnchorMode::Taskbar
    let mut gs = PawGestureState::default();
    gs.begin_press((960, 520), (960, 520), PawAnchorMode::FreeStay, primary, t0);
    let d0 = gs.tick(
        t0 + std::time::Duration::from_millis(20),
        0.016,
        Some((1280, 1048)),
        true,
        false,
        &[primary],
        None,
        false,
    );
    assert_eq!(d0, GestureOutcome::EnteredDrag);
    assert!(gs.is_snapping_to_taskbar(None, false));
    assert_eq!(gs.drag_status_hint(None, false), Some("松手嵌入任务栏"));
    assert!((gs.top_capsule_morph_t(false) - 1.0).abs() < 1e-4);

    let settled = gs.tick(
        t0 + std::time::Duration::from_millis(40),
        0.016,
        Some((1280, 1048)),
        false,
        false,
        &[primary],
        None,
        false,
    );
    assert!(matches!(
        settled,
        GestureOutcome::Settled {
            mode: PawAnchorMode::Taskbar,
            monitor_index: 0,
            ..
        }
    ));

    // 2. 已嵌入任务栏时：横向微调仍留在任务栏，向上拖出超过阈值后脱离为 FreeStay
    let mut gs_tb = PawGestureState::default();
    gs_tb.begin_press((1360, 1056), (1360, 1056), PawAnchorMode::Taskbar, primary, t0);
    let d1 = gs_tb.tick(
        t0 + std::time::Duration::from_millis(20),
        0.016,
        Some((1420, 1054)),
        true,
        false,
        &[primary],
        None,
        false,
    );
    assert_eq!(d1, GestureOutcome::EnteredDrag);
    assert!(gs_tb.is_snapping_to_taskbar(None, false));
    assert_eq!(
        gs_tb.drag_status_hint(None, false),
        Some("嵌入任务栏 · 向上拖出脱离")
    );

    let stay_tb = gs_tb.tick(
        t0 + std::time::Duration::from_millis(40),
        0.016,
        Some((1430, 1052)),
        false,
        false,
        &[primary],
        None,
        false,
    );
    assert!(matches!(
        stay_tb,
        GestureOutcome::Settled {
            mode: PawAnchorMode::Taskbar,
            ..
        }
    ));

    // 3. 从任务栏向上拖离到桌面中央 -> 脱离任务栏成为 FreeStay
    let mut gs_out = PawGestureState::default();
    gs_out.begin_press((1360, 1056), (1360, 1056), PawAnchorMode::Taskbar, primary, t0);
    let _ = gs_out.tick(
        t0 + std::time::Duration::from_millis(20),
        0.016,
        Some((1360, 1040)),
        true,
        false,
        &[primary],
        None,
        false,
    );
    let _ = gs_out.tick(
        t0 + std::time::Duration::from_millis(40),
        0.016,
        Some((1100, 720)),
        true,
        false,
        &[primary],
        None,
        false,
    );
    assert!(!gs_out.is_snapping_to_taskbar(None, false));
    let freed = gs_out.tick(
        t0 + std::time::Duration::from_millis(60),
        0.016,
        Some((1100, 720)),
        false,
        false,
        &[primary],
        None,
        false,
    );
    assert!(matches!(
        freed,
        GestureOutcome::Settled {
            mode: PawAnchorMode::FreeStay,
            ..
        }
    ));
}

fn sample_win11_target() -> (MonitorWorkArea, TaskbarFlightTarget) {
    let mon = MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1032),
        scale_factor_x100: 100,
        primary: true,
    };
    let geom = TaskbarGeometry {
        taskbar_rect: (0, 1032, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1268, 1672),
        alt_free_band_x: Some((160, 652)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    (
        mon,
        TaskbarFlightTarget {
            geom,
            capsule_w_pt: 200.0,
            capsule_h_pt: 36.0,
        },
    )
}

fn run_slingshot_to_settle(
    mon: MonitorWorkArea,
    anchor_px: (i32, i32),
    pull_px: (i32, i32),
    target: Option<TaskbarFlightTarget>,
) -> (Option<TaskbarDockSlot>, GestureOutcome) {
    let t0 = Instant::now();
    let mut gs = PawGestureState::default();
    gs.begin_press_button(
        anchor_px,
        anchor_px,
        PawAnchorMode::FreeStay,
        mon,
        PawPressKind::Secondary,
        t0,
    );
    let aim_ev = gs.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(16),
        0.016,
        Some(pull_px),
        false,
        true,
        false,
        &[mon],
        None,
        false,
        target,
    );
    assert_eq!(aim_ev, GestureOutcome::EnteredAiming);
    // One aiming tick to update pull_pt & preview
    let _ = gs.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(32),
        0.016,
        Some(pull_px),
        false,
        true,
        false,
        &[mon],
        None,
        false,
        target,
    );
    let preview = gs
        .aim_overlay_snapshot()
        .and_then(|s| s.taskbar_dock_preview);
    let launch_ev = gs.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(48),
        0.016,
        Some(pull_px),
        false,
        false,
        false,
        &[mon],
        None,
        false,
        target,
    );
    assert_eq!(launch_ev, GestureOutcome::Launched);

    let mut settled = GestureOutcome::None;
    for i in 0..420 {
        let out = gs.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(64 + i * 16),
            1.0 / 60.0,
            Some(pull_px),
            false,
            false,
            false,
            &[mon],
            None,
            false,
            target,
        );
        if matches!(out, GestureOutcome::Settled { .. }) {
            settled = out;
            break;
        }
    }
    (preview, settled)
}

#[test]
fn downward_slingshot_docks_directly_into_right_and_left_win11_taskbar_bands() {
    let (mon, target) = sample_win11_target();

    // 1. Aim straight down into Win11 right free band (1268..1672)
    let (preview_r, settled_r) =
        run_slingshot_to_settle(mon, (1470, 540), (1470, 380), Some(target));
    let slot_r = preview_r.expect("aim preview should highlight Win11 right taskbar slot");
    assert!(!slot_r.is_alt_band);
    match settled_r {
        GestureOutcome::Settled {
            mode,
            monitor_index,
            top_x,
            taskbar_use_alt_band,
            ..
        } => {
            assert_eq!(mode, PawAnchorMode::Taskbar);
            assert_eq!(monitor_index, 0);
            assert!(!taskbar_use_alt_band);
            assert!(
                (top_x - slot_r.dock_x_frac).abs() < 1e-4,
                "settled top_x {top_x} must match preview dock_x_frac {}",
                slot_r.dock_x_frac
            );
        }
        other => panic!("expected Settled to Taskbar right band, got {other:?}"),
    }

    // 2. Aim straight down into Win11 left alt_free_band_x (160..652)
    let (preview_l, settled_l) =
        run_slingshot_to_settle(mon, (400, 540), (400, 380), Some(target));
    let slot_l = preview_l.expect("aim preview should highlight Win11 left alt taskbar slot");
    assert!(slot_l.is_alt_band);
    match settled_l {
        GestureOutcome::Settled {
            mode,
            monitor_index,
            top_x,
            taskbar_use_alt_band,
            ..
        } => {
            assert_eq!(mode, PawAnchorMode::Taskbar);
            assert_eq!(monitor_index, 0);
            assert!(taskbar_use_alt_band);
            assert!(
                (top_x - slot_l.dock_x_frac).abs() < 1e-4,
                "settled top_x {top_x} must match preview dock_x_frac {}",
                slot_l.dock_x_frac
            );
        }
        other => panic!("expected Settled to Taskbar left alt band, got {other:?}"),
    }
}

#[test]
fn bank_shot_off_side_wall_docks_into_available_taskbar_band() {
    let (mon, target) = sample_win11_target();
    // Pull up-right-ish from near right side so launch goes down-right into the right wall (x=1898),
    // rebounds left-downward into the right free band (1268..1672).
    // Anchor (1760, 620), pull (1660, 480) -> launch dir (+100, +140) hits right wall around y~810,
    // bounces leftward with x ~ 1898 - (140*0.84)*(200/140) ~ 1730 -> adjust angle slightly sharper.
    // Anchor (1760, 500), pull (1600, 380) -> dir (+160, +120):
    // To right wall (dx=298) takes ~1.86 units -> y=380+223=603; then down 407pt -> dx_left = 407*(160*0.84/120)=456 -> x=1898-456=1442 (dead center of 1268..1672!).
    let (preview, settled) =
        run_slingshot_to_settle(mon, (1760, 500), (1600, 380), Some(target));
    let slot = preview.expect("single-bank shot into taskbar should preview dock slot");
    assert!(!slot.is_alt_band);
    assert!(matches!(
        settled,
        GestureOutcome::Settled {
            mode: PawAnchorMode::Taskbar,
            taskbar_use_alt_band: false,
            ..
        }
    ));
}

#[test]
fn crowded_autohide_secondary_and_occupied_tray_shots_bounce_cleanly_to_freestay() {
    let (mon, base_target) = sample_win11_target();
    let bounds = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);

    // Helper: verify step_flight_euler_with_taskbar hits BouncedBottom and does NOT dock
    let assert_bounces_not_docks = |b: MonitorBoundsPt, target: &TaskbarFlightTarget, start_x: f32| {
        let mut pos = Pos2::new(start_x, b.max_y - 120.0);
        let mut vel = Vec2::new(0.0, 520.0);
        let (_, preview) = predict_trajectory_with_taskbar(pos, vel, b, 54, Some(target));
        assert!(preview.is_none(), "blocked/occupied shot must not preview taskbar slot");
        let mut bounces = 0u32;
        let mut elapsed = 0.0f32;
        let mut saw_bottom_bounce = false;
        let mut final_ev = FlightStepEvent::InFlight;
        for _ in 0..400 {
            let ev = step_flight_euler_with_taskbar(
                &mut pos,
                &mut vel,
                b,
                1.0 / 60.0,
                &mut bounces,
                &mut elapsed,
                Some(target),
            );
            if ev == FlightStepEvent::BouncedBottom {
                saw_bottom_bounce = true;
            }
            assert!(
                !matches!(ev, FlightStepEvent::SnappedTaskbar(_)),
                "blocked/occupied shot must never dock to taskbar"
            );
            if matches!(
                ev,
                FlightStepEvent::SettledFreeStay | FlightStepEvent::SnappedTop { .. }
            ) {
                final_ev = ev;
                break;
            }
        }
        assert!(saw_bottom_bounce, "shot should bounce off bottom edge");
        assert_eq!(final_ev, FlightStepEvent::SettledFreeStay);
    };

    // 1. Crowded taskbar (< 96pt on both bands)
    let mut crowded = base_target;
    crowded.geom.free_band_x = (1600, 1670);
    crowded.geom.alt_free_band_x = Some((160, 230));
    assert_bounces_not_docks(bounds, &crowded, 1635.0);

    // 2. Auto-hide taskbar
    let mut auto_hide = base_target;
    auto_hide.geom.auto_hide = true;
    assert_bounces_not_docks(bounds, &auto_hide, 1470.0);

    // 3. Secondary monitor without matching taskbar
    let sec_mon = MonitorWorkArea {
        index: 1,
        work_area: (1920, 0, 3840, 1080),
        scale_factor_x100: 100,
        primary: false,
    };
    let sec_bounds = MonitorBoundsPt::from_monitor(sec_mon, FLOATING_PAW_RADIUS_PT);
    assert_bounces_not_docks(sec_bounds, &base_target, 1470.0);

    // 4. Aimed at occupied system tray (x=1840 > 1672 + 36)
    assert_bounces_not_docks(bounds, &base_target, 1840.0);
}

#[test]
fn upward_launch_from_bottom_never_false_docks_and_weak_downward_shot_settles_freestay() {
    let (mon, target) = sample_win11_target();
    let bounds = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);

    // 1. Upward shot starting right at bounds.max_y (e.g. BesideCat near taskbar) -> snaps to TopFixed
    let anchor = Pos2::new(1470.0, 960.0);
    let pull = Pos2::new(1470.0, bounds.max_y);
    let (vel, _) =
        compute_aim_launch_vector(anchor, pull, bounds, EDGE_CHARGE_FULL_SECS).unwrap();
    assert!(vel.y < -1500.0);
    let (_, preview_up) = predict_trajectory_with_taskbar(pull, vel, bounds, 54, Some(&target));
    assert!(preview_up.is_none());

    let mut p = pull;
    let mut v = vel;
    let mut b = 0u32;
    let mut t = 0.0f32;
    let mut reached = FlightStepEvent::InFlight;
    for _ in 0..300 {
        let ev = step_flight_euler_with_taskbar(
            &mut p,
            &mut v,
            bounds,
            1.0 / 60.0,
            &mut b,
            &mut t,
            Some(&target),
        );
        assert!(!matches!(ev, FlightStepEvent::SnappedTaskbar(_)));
        if matches!(ev, FlightStepEvent::SnappedTop { .. }) {
            reached = ev;
            break;
        }
    }
    assert!(matches!(reached, FlightStepEvent::SnappedTop { .. }));

    // 2. Weak downward shot decaying below STOP_SPEED_PT before reaching bottom -> SettledFreeStay
    let mut p_weak = Pos2::new(1470.0, 140.0);
    let mut v_weak = Vec2::new(0.0, 420.0);
    let (_, preview_weak) =
        predict_trajectory_with_taskbar(p_weak, v_weak, bounds, 54, Some(&target));
    assert!(preview_weak.is_none());
    let mut bw = 0u32;
    let mut tw = 0.0f32;
    let mut weak_end = FlightStepEvent::InFlight;
    for _ in 0..420 {
        let ev = step_flight_euler_with_taskbar(
            &mut p_weak,
            &mut v_weak,
            bounds,
            1.0 / 60.0,
            &mut bw,
            &mut tw,
            Some(&target),
        );
        if !matches!(ev, FlightStepEvent::InFlight) {
            weak_end = ev;
            break;
        }
    }
    assert_eq!(weak_end, FlightStepEvent::SettledFreeStay);
    assert!(p_weak.y < bounds.max_y);

    // 3. Symmetric top-edge pull charging gives full downward launch power
    let top_anchor = Pos2::new(1470.0, 48.0);
    let top_pull = Pos2::new(1470.0, bounds.min_y);
    let (down_vel, down_power) =
        compute_aim_launch_vector(top_anchor, top_pull, bounds, EDGE_CHARGE_FULL_SECS).unwrap();
    assert!(down_power >= 0.99);
    assert!(down_vel.y > 1800.0);
}

#[test]
fn top_taskbar_docks_when_space_available_and_falls_back_to_top_fixed_when_crowded() {
    let mon_top = MonitorWorkArea {
        index: 0,
        work_area: (0, 48, 1920, 1080),
        scale_factor_x100: 100,
        primary: true,
    };
    let top_tb_avail = TaskbarFlightTarget {
        geom: TaskbarGeometry {
            taskbar_rect: (0, 0, 1920, 48),
            edge: TaskbarEdge::Top,
            free_band_x: (1200, 1680),
            alt_free_band_x: None,
            scale_factor_x100: 100,
            auto_hide: false,
        },
        capsule_w_pt: 200.0,
        capsule_h_pt: 36.0,
    };
    // Shoot upward into available top taskbar band (x=1440)
    let (preview_ok, settled_ok) =
        run_slingshot_to_settle(mon_top, (1440, 400), (1440, 560), Some(top_tb_avail));
    let slot = preview_ok.expect("available top taskbar should preview dock slot");
    assert_eq!(slot.edge, TaskbarEdge::Top);
    assert!(matches!(
        settled_ok,
        GestureOutcome::Settled {
            mode: PawAnchorMode::Taskbar,
            ..
        }
    ));

    // Crowded top taskbar -> falls back cleanly to TopFixed
    let mut top_tb_crowded = top_tb_avail;
    top_tb_crowded.geom.free_band_x = (1610, 1680);
    let (preview_bad, settled_bad) =
        run_slingshot_to_settle(mon_top, (1440, 400), (1440, 560), Some(top_tb_crowded));
    assert!(preview_bad.is_none());
    assert!(matches!(
        settled_bad,
        GestureOutcome::Settled {
            mode: PawAnchorMode::TopFixed,
            ..
        }
    ));
}

fn sample_secondary_win11_target() -> (MonitorWorkArea, TaskbarFlightTarget) {
    let mon = MonitorWorkArea {
        index: 1,
        work_area: (1920, 0, 3840, 1032),
        scale_factor_x100: 100,
        primary: false,
    };
    let geom = TaskbarGeometry {
        taskbar_rect: (1920, 1032, 3840, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (3188, 3748),
        alt_free_band_x: Some((1936, 2572)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    (
        mon,
        TaskbarFlightTarget {
            geom,
            capsule_w_pt: 200.0,
            capsule_h_pt: 36.0,
        },
    )
}

#[test]
fn secondary_monitor_drag_snaps_to_taskbar_and_respects_missing_or_autohide_taskbar() {
    let (primary, mut primary_target) = sample_win11_target();
    let (secondary, sec_target) = sample_secondary_win11_target();
    let dual_mons = [primary, secondary];
    let t0 = Instant::now();

    // 1. Drag to bottom right band on secondary monitor (index 1, primary: false) -> Taskbar
    let mut gs = PawGestureState::default();
    gs.begin_press((2880, 520), (2880, 520), PawAnchorMode::FreeStay, secondary, t0);
    let d0 = gs.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(20),
        0.016,
        Some((3460, 1048)),
        true,
        false,
        false,
        &dual_mons,
        None,
        false,
        Some(sec_target),
    );
    assert_eq!(d0, GestureOutcome::EnteredDrag);
    assert!(gs.is_snapping_to_taskbar(None, false));
    assert_eq!(gs.drag_status_hint(None, false), Some("松手嵌入任务栏"));
    assert!((gs.top_capsule_morph_t(false) - 1.0).abs() < 1e-4);

    let settled_r = gs.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(40),
        0.016,
        Some((3460, 1048)),
        false,
        false,
        false,
        &dual_mons,
        None,
        false,
        Some(sec_target),
    );
    assert!(matches!(
        settled_r,
        GestureOutcome::Settled {
            mode: PawAnchorMode::Taskbar,
            monitor_index: 1,
            taskbar_use_alt_band: false,
            ..
        }
    ));

    // 2. Drag to bottom left alt band on secondary monitor -> Taskbar (alt band)
    let mut gs_alt = PawGestureState::default();
    gs_alt.begin_press((2880, 520), (2880, 520), PawAnchorMode::FreeStay, secondary, t0);
    let _ = gs_alt.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(20),
        0.016,
        Some((2240, 1048)),
        true,
        false,
        false,
        &dual_mons,
        None,
        false,
        Some(sec_target),
    );
    assert!(gs_alt.is_snapping_to_taskbar(None, false));
    let settled_l = gs_alt.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(40),
        0.016,
        Some((2240, 1048)),
        false,
        false,
        false,
        &dual_mons,
        None,
        false,
        Some(sec_target),
    );
    assert!(matches!(
        settled_l,
        GestureOutcome::Settled {
            mode: PawAnchorMode::Taskbar,
            monitor_index: 1,
            taskbar_use_alt_band: true,
            ..
        }
    ));

    // 3. Secondary monitor WITHOUT taskbar (target = None) does NOT snap to bottom
    let mut gs_no_tb = PawGestureState::default();
    gs_no_tb.begin_press((2880, 520), (2880, 520), PawAnchorMode::FreeStay, secondary, t0);
    let _ = gs_no_tb.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(20),
        0.016,
        Some((3460, 1048)),
        true,
        false,
        false,
        &dual_mons,
        None,
        false,
        None,
    );
    assert!(!gs_no_tb.is_snapping_to_taskbar(None, false));
    let settled_no_tb = gs_no_tb.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(40),
        0.016,
        Some((3460, 1048)),
        false,
        false,
        false,
        &dual_mons,
        None,
        false,
        None,
    );
    assert!(matches!(
        settled_no_tb,
        GestureOutcome::Settled {
            mode: PawAnchorMode::FreeStay,
            monitor_index: 1,
            ..
        }
    ));

    // 4. Primary monitor with auto-hide taskbar does NOT snap to bottom
    primary_target.geom.auto_hide = true;
    let mut gs_auto = PawGestureState::default();
    gs_auto.begin_press((960, 520), (960, 520), PawAnchorMode::FreeStay, primary, t0);
    let _ = gs_auto.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(20),
        0.016,
        Some((1280, 1048)),
        true,
        false,
        false,
        &dual_mons,
        None,
        false,
        Some(primary_target),
    );
    assert!(!gs_auto.is_snapping_to_taskbar(None, false));
    let settled_auto = gs_auto.tick_buttons_with_taskbar(
        t0 + std::time::Duration::from_millis(40),
        0.016,
        Some((1280, 1048)),
        false,
        false,
        false,
        &dual_mons,
        None,
        false,
        Some(primary_target),
    );
    assert!(matches!(
        settled_auto,
        GestureOutcome::Settled {
            mode: PawAnchorMode::FreeStay,
            monitor_index: 0,
            ..
        }
    ));
}

#[test]
fn secondary_monitor_slingshot_docks_directly_into_taskbar_bands() {
    let (sec_mon, sec_target) = sample_secondary_win11_target();

    // 1. Shoot straight down into secondary right free band (3188..3748)
    let (preview_r, settled_r) =
        run_slingshot_to_settle(sec_mon, (3468, 540), (3468, 380), Some(sec_target));
    let slot_r = preview_r.expect("aim preview should highlight secondary right taskbar slot");
    assert!(!slot_r.is_alt_band);
    match settled_r {
        GestureOutcome::Settled {
            mode,
            monitor_index,
            top_x,
            taskbar_use_alt_band,
            ..
        } => {
            assert_eq!(mode, PawAnchorMode::Taskbar);
            assert_eq!(monitor_index, 1);
            assert!(!taskbar_use_alt_band);
            assert!(
                (top_x - slot_r.dock_x_frac).abs() < 1e-4,
                "settled top_x {top_x} must match preview dock_x_frac {}",
                slot_r.dock_x_frac
            );
        }
        other => panic!("expected Settled to secondary Taskbar right band, got {other:?}"),
    }

    // 2. Shoot straight down into secondary left alt band (1936..2572)
    let (preview_l, settled_l) =
        run_slingshot_to_settle(sec_mon, (2254, 540), (2254, 380), Some(sec_target));
    let slot_l = preview_l.expect("aim preview should highlight secondary left alt taskbar slot");
    assert!(slot_l.is_alt_band);
    match settled_l {
        GestureOutcome::Settled {
            mode,
            monitor_index,
            top_x,
            taskbar_use_alt_band,
            ..
        } => {
            assert_eq!(mode, PawAnchorMode::Taskbar);
            assert_eq!(monitor_index, 1);
            assert!(taskbar_use_alt_band);
            assert!(
                (top_x - slot_l.dock_x_frac).abs() < 1e-4,
                "settled top_x {top_x} must match preview dock_x_frac {}",
                slot_l.dock_x_frac
            );
        }
        other => panic!("expected Settled to secondary Taskbar left alt band, got {other:?}"),
    }
}

#[test]
fn horizontal_center_snap_engages_at_8pt_releases_at_18pt_and_settles_exact_center() {
    let mid = 960.0_f32;
    // Far from center -> inactive
    let (x0, s0, p0, _) = step_horizontal_center_snap(900.0, mid, false);
    assert_eq!(x0, 900.0);
    assert!(!s0);
    assert_eq!(p0, 0.0);

    // Approaching within 24pt (12pt away) -> active, not snapped yet
    let (x1, s1, p1, dx1) = step_horizontal_center_snap(948.0, mid, false);
    assert_eq!(x1, 948.0);
    assert!(!s1);
    assert!((p1 - 0.5).abs() < 1e-4);
    assert!((dx1 - 12.0).abs() < 1e-4);

    // Within 8pt -> engages exact center snap
    let (x2, s2, p2, dx2) = step_horizontal_center_snap(953.0, mid, false);
    assert_eq!(x2, mid);
    assert!(s2);
    assert_eq!(p2, 1.0);
    assert_eq!(dx2, 0.0);

    // Hysteresis: still snapped at 16pt away while previously snapped
    let (x3, s3, _, _) = step_horizontal_center_snap(976.0, mid, true);
    assert_eq!(x3, mid);
    assert!(s3);

    // Beyond 18pt -> releases snap
    let (x4, s4, _, _) = step_horizontal_center_snap(980.0, mid, true);
    assert_eq!(x4, 980.0);
    assert!(!s4);

    // Full gesture drag along top edge settles to exact 0.5
    let mon = MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    };
    let t0 = Instant::now();
    let mut gs = PawGestureState::default();
    gs.begin_press((800, 18), (800, 18), PawAnchorMode::TopFixed, mon, t0);
    let _ = gs.tick(
        t0 + std::time::Duration::from_millis(20),
        0.016,
        Some((954, 18)),
        true,
        false,
        &[mon],
        None,
        false,
    );
    let fb = gs
        .center_snap_feedback(t0 + std::time::Duration::from_millis(30))
        .expect("center snap feedback should be active");
    assert!(fb.active && fb.snapped);
    let outcome = gs.tick(
        t0 + std::time::Duration::from_millis(40),
        0.016,
        Some((954, 18)),
        false,
        false,
        &[mon],
        None,
        false,
    );
    match outcome {
        GestureOutcome::Settled { mode, top_x, .. } => {
            assert_eq!(mode, PawAnchorMode::TopFixed);
            assert!((top_x - 0.5).abs() < 1e-5, "expected exact 0.5 center, got {top_x}");
        }
        other => panic!("expected Settled at top center, got {other:?}"),
    }
}
