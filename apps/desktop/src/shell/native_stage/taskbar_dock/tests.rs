use super::*;

fn mon_1080p(scale_x100: u32, tb_h_px: i32) -> MonitorWorkArea {
    MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1080 - tb_h_px),
        scale_factor_x100: scale_x100,
        primary: true,
    }
}

fn win11_taskbar(scale_x100: i32, tray_w_pt: f32) -> TaskbarGeometry {
    let ppp = scale_x100 as f32 / 100.0;
    let tb_h = (48.0 * ppp).round() as i32;
    let tb_rect = (0, 1080 - tb_h, 1920, 1080);
    let tray_w = (tray_w_pt * ppp).round() as i32;
    let children = ProbedTaskbarChildren {
        tray_notify: Some((1920 - tray_w, 1080 - tb_h, 1920, 1080)),
        has_xaml_bridge: true,
        ..Default::default()
    };
    let (free_band_x, alt_free_band_x) =
        compute_taskbar_free_bands(tb_rect, TaskbarEdge::Bottom, scale_x100, children, true, true);
    TaskbarGeometry {
        taskbar_rect: tb_rect,
        edge: TaskbarEdge::Bottom,
        free_band_x,
        alt_free_band_x,
        scale_factor_x100: scale_x100,
        auto_hide: false,
    }
}

#[test]
fn win11_1080p_100pct_and_150pct_collapsed_centered_never_overlaps_tray() {
    // 100% DPI: 48px taskbar (y = 1032..1080), tray = 1680..1920
    let tb_100 = win11_taskbar(100, 240.0);
    let mons_100 = [mon_1080p(100, 48)];
    let tray_left_100 = 1920 - 240;

    let p100 = resolve_taskbar_docked_placement(
        Some(&tb_100),
        &mons_100,
        Some(0),
        1.0,
        220.0,
        33.0,
        false,
        360.0,
        240.0,
        None,
    );
    let w100 = (p100.win_w_pt * p100.monitor_ppp).round() as i32;
    let h100 = (p100.win_h_pt * p100.monitor_ppp).round() as i32;
    assert_eq!(p100.resolved_monitor, 0);
    assert!((p100.monitor_ppp - 1.0).abs() < 1e-4);
    assert!(p100.panel_opens_upward);
    assert!(
        p100.win_y_px >= tb_100.taskbar_rect.1 && p100.win_y_px + h100 <= tb_100.taskbar_rect.3,
        "100% 胶囊必须垂直位于任务栏内: y={}, h={}, tb={:?}",
        p100.win_y_px,
        h100,
        tb_100.taskbar_rect
    );
    let cap_cy_100 = p100.win_y_px + h100 / 2;
    let tb_cy_100 = (tb_100.taskbar_rect.1 + tb_100.taskbar_rect.3) / 2;
    assert!((cap_cy_100 - tb_cy_100).abs() <= 1);
    assert!(
        p100.win_x_px >= tb_100.free_band_x.0 && p100.win_x_px + w100 <= tray_left_100 - 8,
        "100% 胶囊不得重叠 TrayNotifyWnd: x={}, w={}, tray_left={}",
        p100.win_x_px,
        w100,
        tray_left_100
    );

    // 150% DPI: 72px taskbar (y = 1008..1080), tray = 1620..1920 (200pt)
    let tb_150 = win11_taskbar(150, 200.0);
    let mons_150 = [mon_1080p(150, 72)];
    let tray_left_150 = 1920 - 300;

    let p150 = resolve_taskbar_docked_placement(
        Some(&tb_150),
        &mons_150,
        Some(0),
        1.0,
        180.0,
        33.0,
        false,
        360.0,
        240.0,
        None,
    );
    let w150 = (p150.win_w_pt * p150.monitor_ppp).round() as i32;
    let h150 = (p150.win_h_pt * p150.monitor_ppp).round() as i32;
    assert!((p150.monitor_ppp - 1.5).abs() < 1e-4);
    assert!(
        p150.win_y_px >= tb_150.taskbar_rect.1 && p150.win_y_px + h150 <= tb_150.taskbar_rect.3,
        "150% 胶囊必须垂直位于任务栏内: y={}, h={}, tb={:?}",
        p150.win_y_px,
        h150,
        tb_150.taskbar_rect
    );
    let cap_cy_150 = p150.win_y_px + h150 / 2;
    let tb_cy_150 = (tb_150.taskbar_rect.1 + tb_150.taskbar_rect.3) / 2;
    assert!((cap_cy_150 - tb_cy_150).abs() <= 1);
    assert!(
        p150.win_x_px >= tb_150.free_band_x.0 && p150.win_x_px + w150 <= tray_left_150 - 12,
        "150% 胶囊不得重叠 TrayNotifyWnd: x={}, w={}, tray_left={}",
        p150.win_x_px,
        w150,
        tray_left_150
    );
}

#[test]
fn expanded_panel_opens_upward_inside_monitor_and_locks_capsule_anchor() {
    let tb = win11_taskbar(100, 240.0);
    let mons = [mon_1080p(100, 48)];

    let collapsed = resolve_taskbar_docked_placement(
        Some(&tb),
        &mons,
        Some(0),
        1.0,
        220.0,
        33.0,
        false,
        520.0,
        320.0,
        None,
    );
    let expanded = resolve_taskbar_docked_placement(
        Some(&tb),
        &mons,
        Some(0),
        1.0,
        220.0,
        33.0,
        true,
        520.0,
        320.0,
        None,
    );
    let exp_w_px = (expanded.win_w_pt * expanded.monitor_ppp).round() as i32;
    let exp_h_px = (expanded.win_h_pt * expanded.monitor_ppp).round() as i32;

    assert!(expanded.panel_opens_upward);
    assert!(expanded.win_x_px >= 0 && expanded.win_x_px + exp_w_px <= 1920);
    assert!(expanded.win_y_px >= 4, "不得越过显示器顶边");
    assert!(expanded.win_y_px < tb.taskbar_rect.1, "面板必须向上展开到任务栏上方");
    assert!(expanded.win_y_px + exp_h_px <= tb.taskbar_rect.3);
    assert!(expanded.paw_center_y_in_win > expanded.win_h_pt * 0.5);

    // 收起与展开期间，胶囊中心屏幕坐标保持锁定无跳变
    let col_cx = collapsed.win_x_px as f32 + collapsed.paw_center_x_in_win;
    let exp_cx = expanded.win_x_px as f32 + expanded.paw_center_x_in_win;
    assert!((col_cx - exp_cx).abs() <= 1.0, "X 跳变: {col_cx} vs {exp_cx}");

    let col_cy = collapsed.win_y_px as f32 + collapsed.paw_center_y_in_win;
    let exp_cy = expanded.win_y_px as f32 + expanded.paw_center_y_in_win;
    assert!((col_cy - exp_cy).abs() <= 1.0, "Y 跳变: {col_cy} vs {exp_cy}");

    // 超高面板自动夹紧至 wa_top + 4px
    let huge = resolve_taskbar_docked_placement(
        Some(&tb),
        &mons,
        Some(0),
        0.5,
        220.0,
        33.0,
        true,
        400.0,
        1400.0,
        None,
    );
    assert!(huge.win_y_px >= 4);
}

#[test]
fn crowded_taskbar_uses_alt_band_then_lifts_cleanly_above_taskbar() {
    let mons = [mon_1080p(100, 48)];

    // 1. 主空白区过窄 (90px)，备用左侧空白区够宽 (360px) -> 切到 alt_free_band_x
    let tb_alt = TaskbarGeometry {
        taskbar_rect: (0, 1032, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1580, 1670),
        alt_free_band_x: Some((180, 540)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    let p_alt = resolve_taskbar_docked_placement(
        Some(&tb_alt),
        &mons,
        Some(0),
        0.5,
        220.0,
        33.0,
        false,
        340.0,
        240.0,
        None,
    );
    assert!(p_alt.win_x_px >= 180 && p_alt.win_x_px + 220 <= 540);
    assert!(p_alt.win_y_px >= 1032 && p_alt.win_y_px + 33 <= 1080);

    // 2. 两侧空白区均略窄于期望宽度，但较宽一侧 >= 96pt -> 仍嵌入任务栏并钳制胶囊宽度，不触碰托盘
    let tb_tight = TaskbarGeometry {
        taskbar_rect: (0, 1032, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1490, 1670),
        alt_free_band_x: Some((160, 280)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    let p_clamped = resolve_taskbar_docked_placement(
        Some(&tb_tight),
        &mons,
        Some(0),
        1.0,
        260.0,
        36.0,
        false,
        340.0,
        240.0,
        None,
    );
    let cw_px = (p_clamped.win_w_pt * p_clamped.monitor_ppp).round() as i32;
    let ch_px = (p_clamped.win_h_pt * p_clamped.monitor_ppp).round() as i32;
    assert!(
        p_clamped.win_y_px >= 1032 && p_clamped.win_y_px + ch_px <= 1080,
        "180pt 空白区应直接嵌入任务栏内: y={}, h={}",
        p_clamped.win_y_px,
        ch_px
    );
    assert!(p_clamped.win_x_px >= 1490 && p_clamped.win_x_px + cw_px <= 1670);
    assert!((p_clamped.win_w_pt - 180.0).abs() < 1e-3);

    // 3. 主/备空白区均不足 96pt -> 自动上浮到任务栏顶边上方至少 4pt，避免撞上图标
    let tb_crowded = TaskbarGeometry {
        taskbar_rect: (0, 1032, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1600, 1670),
        alt_free_band_x: Some((160, 240)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    let p_lifted = resolve_taskbar_docked_placement(
        Some(&tb_crowded),
        &mons,
        Some(0),
        1.0,
        220.0,
        33.0,
        false,
        340.0,
        240.0,
        None,
    );
    let h_px = (p_lifted.win_h_pt * p_lifted.monitor_ppp).round() as i32;
    assert!(
        p_lifted.win_y_px + h_px <= tb_crowded.taskbar_rect.1 - 4,
        "拥挤任务栏必须上浮到任务栏顶边之上 4pt: bottom={}, tb_top={}",
        p_lifted.win_y_px + h_px,
        tb_crowded.taskbar_rect.1
    );
    assert!(p_lifted.win_x_px >= 0 && p_lifted.win_x_px + 220 <= 1920);
}

#[test]
fn auto_hide_and_missing_taskbar_fall_back_to_work_area_bottom_upward() {
    let mons = [MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1080),
        scale_factor_x100: 100,
        primary: true,
    }];

    // Missing taskbar (None)
    let p_none = resolve_taskbar_docked_placement(
        None,
        &mons,
        Some(0),
        0.85,
        220.0,
        33.0,
        false,
        360.0,
        240.0,
        None,
    );
    let h_none = (p_none.win_h_pt * p_none.monitor_ppp).round() as i32;
    assert_eq!(p_none.win_y_px, 1080 - h_none - 4);
    assert!(p_none.panel_opens_upward);

    // Auto-hide taskbar
    let tb_hidden = TaskbarGeometry {
        taskbar_rect: (0, 1078, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1200, 1672),
        alt_free_band_x: None,
        scale_factor_x100: 100,
        auto_hide: true,
    };
    let p_auto_exp = resolve_taskbar_docked_placement(
        Some(&tb_hidden),
        &mons,
        Some(0),
        0.85,
        220.0,
        33.0,
        true,
        360.0,
        240.0,
        None,
    );
    let h_auto = (p_auto_exp.win_h_pt * p_auto_exp.monitor_ppp).round() as i32;
    assert_eq!(p_auto_exp.win_y_px + h_auto, 1080 - 4);
    assert!(p_auto_exp.win_y_px >= 4);
    assert!(p_auto_exp.panel_opens_upward);
    assert!(p_auto_exp.paw_center_y_in_win > p_auto_exp.win_h_pt * 0.5);
}

#[test]
fn helpers_edge_classification_win10_bands_and_anchor_flag() {
    assert!(taskbar_capsule_anchor_bottom(true));
    assert!(!taskbar_capsule_anchor_bottom(false));

    let mon = (0, 0, 1920, 1080);
    assert_eq!(classify_taskbar_edge((0, 1032, 1920, 1080), mon), TaskbarEdge::Bottom);
    assert_eq!(classify_taskbar_edge((0, 0, 1920, 40), mon), TaskbarEdge::Top);
    assert_eq!(classify_taskbar_edge((0, 0, 62, 1080), mon), TaskbarEdge::Left);
    assert_eq!(classify_taskbar_edge((1858, 0, 1920, 1080), mon), TaskbarEdge::Right);

    assert!(detect_auto_hide(true, (0, 1032, 1920, 1080), TaskbarEdge::Bottom, Some(mon)));
    assert!(detect_auto_hide(false, (0, 1078, 1920, 1080), TaskbarEdge::Bottom, Some(mon)));
    assert!(detect_auto_hide(false, (0, 1080, 1920, 1128), TaskbarEdge::Bottom, Some(mon)));
    assert!(!detect_auto_hide(false, (0, 1032, 1920, 1080), TaskbarEdge::Bottom, Some(mon)));

    // Win10 tight MSTaskListWClass
    let win10_children = ProbedTaskbarChildren {
        tray_notify: Some((1680, 1040, 1920, 1080)),
        ms_task_list: Some((120, 1040, 640, 1080)),
        start_btn: Some((0, 1040, 48, 1080)),
        ..Default::default()
    };
    let (band, alt) = compute_taskbar_free_bands(
        (0, 1040, 1920, 1080),
        TaskbarEdge::Bottom,
        100,
        win10_children,
        false,
        false,
    );
    assert_eq!(band, (648, 1672));
    assert_eq!(alt, None);

    // Win10 stretched MSTaskSwWClass reaching TrayNotifyWnd -> conservative right blank band
    let win10_stretched = ProbedTaskbarChildren {
        tray_notify: Some((1680, 1040, 1920, 1080)),
        rebar: Some((360, 1040, 1680, 1080)),
        ms_task_sw: Some((360, 1040, 1680, 1080)),
        start_btn: Some((0, 1040, 48, 1080)),
        ..Default::default()
    };
    let (s_band, s_alt) = compute_taskbar_free_bands(
        (0, 1040, 1920, 1080),
        TaskbarEdge::Bottom,
        100,
        win10_stretched,
        false,
        false,
    );
    assert!(s_band.0 >= 620 && s_band.1 == 1672 && (s_band.1 - s_band.0) >= 400);
    assert_eq!(s_alt, None);

    // Secondary monitor without primary taskbar falls back cleanly to secondary work_area bottom
    let tb_primary = win11_taskbar(100, 240.0);
    let dual_mons = [
        mon_1080p(100, 48),
        MonitorWorkArea {
            index: 1,
            work_area: (1920, 0, 3840, 1080),
            scale_factor_x100: 125,
            primary: false,
        },
    ];
    let p_sec = resolve_taskbar_docked_placement(
        Some(&tb_primary),
        &dual_mons,
        Some(1),
        1.0,
        220.0,
        33.0,
        true,
        360.0,
        240.0,
        None,
    );
    assert_eq!(p_sec.resolved_monitor, 1);
    assert!((p_sec.monitor_ppp - 1.25).abs() < 1e-4);
    assert!(
        p_sec.win_x_px >= 1920 && p_sec.win_x_px + (p_sec.win_w_pt * 1.25).round() as i32 <= 3840
    );
    assert!(p_sec.panel_opens_upward);

    // Top taskbar expands downward
    let tb_top = TaskbarGeometry {
        taskbar_rect: (0, 0, 1920, 40),
        edge: TaskbarEdge::Top,
        free_band_x: (800, 1672),
        alt_free_band_x: None,
        scale_factor_x100: 100,
        auto_hide: false,
    };
    let mons_top = [MonitorWorkArea {
        index: 0,
        work_area: (0, 40, 1920, 1080),
        scale_factor_x100: 100,
        primary: true,
    }];
    let p_top = resolve_taskbar_docked_placement(
        Some(&tb_top),
        &mons_top,
        Some(0),
        1.0,
        220.0,
        33.0,
        true,
        360.0,
        240.0,
        None,
    );
    assert!(!p_top.panel_opens_upward);
    assert!(p_top.win_y_px >= 0 && p_top.win_y_px < 40);
}

#[test]
fn resolve_taskbar_slot_for_impact_covers_bands_rejections_dpi_and_placement_alignment() {
    // 1. Win11 1080p 100% DPI (Widgets on & Widgets off): right band + left alt_free_band_x
    let tb_100 = win11_taskbar(100, 240.0);
    let mon_100 = mon_1080p(100, 48);
    assert!(taskbar_has_available_space(&tb_100, mon_100.work_area));

    let right_mid = (tb_100.free_band_x.0 + tb_100.free_band_x.1) / 2;
    let slot_r = resolve_taskbar_slot_for_impact(
        &tb_100,
        mon_100.work_area,
        right_mid,
        200.0,
        36.0,
        36.0,
    )
    .expect("Win11 right free band should accept impact");
    assert_eq!(slot_r.edge, TaskbarEdge::Bottom);
    assert!(!slot_r.is_alt_band);
    assert!(
        slot_r.slot_rect_px.0 >= tb_100.free_band_x.0
            && slot_r.slot_rect_px.2 <= tb_100.free_band_x.1
    );

    let aligned_r = resolve_taskbar_docked_placement_in_band(
        Some(&tb_100),
        &[mon_100],
        Some(0),
        slot_r.dock_x_frac,
        200.0,
        36.0,
        false,
        564.0,
        354.0,
        None,
        slot_r.is_alt_band,
    );
    assert_eq!(aligned_r.win_x_px, slot_r.slot_rect_px.0);
    assert_eq!(aligned_r.win_y_px, slot_r.slot_rect_px.1);

    // Win11 left alt_free_band_x
    let alt_band = tb_100.alt_free_band_x.expect("Win11 centered has left alt band");
    let left_mid = (alt_band.0 + alt_band.1) / 2;
    let slot_l = resolve_taskbar_slot_for_impact(
        &tb_100,
        mon_100.work_area,
        left_mid,
        200.0,
        36.0,
        36.0,
    )
    .expect("Win11 left alt band should accept impact");
    assert!(slot_l.is_alt_band);
    assert!(slot_l.slot_rect_px.0 >= alt_band.0 && slot_l.slot_rect_px.2 <= alt_band.1);

    let aligned_l = resolve_taskbar_docked_placement_in_band(
        Some(&tb_100),
        &[mon_100],
        Some(0),
        slot_l.dock_x_frac,
        200.0,
        36.0,
        false,
        564.0,
        354.0,
        None,
        slot_l.is_alt_band,
    );
    assert_eq!(aligned_l.win_x_px, slot_l.slot_rect_px.0);
    assert_eq!(aligned_l.win_y_px, slot_l.slot_rect_px.1);

    // Win11 with Widgets disabled exposes wider left blank area down near left edge
    let (no_w_primary, no_w_alt) = compute_taskbar_free_bands(
        (0, 1032, 1920, 1080),
        TaskbarEdge::Bottom,
        100,
        ProbedTaskbarChildren {
            tray_notify: Some((1680, 1032, 1920, 1080)),
            has_xaml_bridge: true,
            ..Default::default()
        },
        true,
        false,
    );
    let no_w_left = no_w_alt.expect("left band present when widgets disabled");
    assert!(no_w_left.0 <= 24 && no_w_left.1 - no_w_left.0 > alt_band.1 - alt_band.0);
    assert!(no_w_primary.1 <= 1672);

    // Occupied center icons & TrayNotifyWnd outside tolerance -> None
    assert!(resolve_taskbar_slot_for_impact(
        &tb_100,
        mon_100.work_area,
        960,
        200.0,
        36.0,
        36.0,
    )
    .is_none());
    assert!(resolve_taskbar_slot_for_impact(
        &tb_100,
        mon_100.work_area,
        1840,
        200.0,
        36.0,
        36.0,
    )
    .is_none());

    // Within ±36pt edge tolerance just outside free_band_x -> snaps cleanly into band
    let slot_tol = resolve_taskbar_slot_for_impact(
        &tb_100,
        mon_100.work_area,
        tb_100.free_band_x.0 - 20,
        200.0,
        36.0,
        36.0,
    )
    .expect("impact within ±36pt edge tolerance should snap into free band");
    assert!(!slot_tol.is_alt_band);
    let aligned_tol = resolve_taskbar_docked_placement_in_band(
        Some(&tb_100),
        &[mon_100],
        Some(0),
        slot_tol.dock_x_frac,
        200.0,
        36.0,
        false,
        564.0,
        354.0,
        None,
        slot_tol.is_alt_band,
    );
    assert_eq!(aligned_tol.win_x_px, slot_tol.slot_rect_px.0);

    // 2. Win10 left-aligned band
    let tb_win10 = TaskbarGeometry {
        taskbar_rect: (0, 1040, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (648, 1672),
        alt_free_band_x: None,
        scale_factor_x100: 100,
        auto_hide: false,
    };
    let mon_win10 = mon_1080p(100, 40);
    let slot_10 = resolve_taskbar_slot_for_impact(
        &tb_win10,
        mon_win10.work_area,
        1100,
        200.0,
        36.0,
        36.0,
    )
    .expect("Win10 free band should accept impact");
    assert!(!slot_10.is_alt_band);
    assert!(slot_10.slot_rect_px.0 >= 648 && slot_10.slot_rect_px.2 <= 1672);

    // 3. Crowded (< 96pt) -> rejected
    let tb_crowded = TaskbarGeometry {
        taskbar_rect: (0, 1032, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1600, 1680),
        alt_free_band_x: Some((160, 240)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    assert!(!taskbar_has_available_space(&tb_crowded, mon_100.work_area));
    assert!(resolve_taskbar_slot_for_impact(
        &tb_crowded,
        mon_100.work_area,
        1640,
        200.0,
        36.0,
        36.0,
    )
    .is_none());

    // 4. Auto-hide -> rejected
    let mut tb_auto = tb_100;
    tb_auto.auto_hide = true;
    assert!(!taskbar_has_available_space(&tb_auto, mon_100.work_area));
    assert!(resolve_taskbar_slot_for_impact(
        &tb_auto,
        mon_100.work_area,
        right_mid,
        200.0,
        36.0,
        36.0,
    )
    .is_none());

    // 5. Vertical taskbar (Left/Right) -> rejected
    let tb_vert = TaskbarGeometry {
        taskbar_rect: (0, 0, 62, 1080),
        edge: TaskbarEdge::Left,
        free_band_x: (0, 62),
        alt_free_band_x: None,
        scale_factor_x100: 100,
        auto_hide: false,
    };
    assert!(!taskbar_has_available_space(&tb_vert, (62, 0, 1920, 1080)));
    assert!(resolve_taskbar_slot_for_impact(
        &tb_vert,
        (62, 0, 1920, 1080),
        30,
        200.0,
        36.0,
        36.0,
    )
    .is_none());

    // 6. Secondary monitor mismatch -> rejected
    let sec_wa = (1920, 0, 3840, 1080);
    assert!(!taskbar_has_available_space(&tb_100, sec_wa));
    assert!(resolve_taskbar_slot_for_impact(
        &tb_100,
        sec_wa,
        right_mid,
        200.0,
        36.0,
        36.0,
    )
    .is_none());

    // 7. 150% DPI alignment & band clamping
    let tb_150 = win11_taskbar(150, 200.0);
    let mon_150 = mon_1080p(150, 72);
    assert!(taskbar_has_available_space(&tb_150, mon_150.work_area));
    let mid_150 = (tb_150.free_band_x.0 + tb_150.free_band_x.1) / 2;
    let slot_150 = resolve_taskbar_slot_for_impact(
        &tb_150,
        mon_150.work_area,
        mid_150,
        220.0,
        36.0,
        36.0,
    )
    .expect("150% DPI right band should accept impact");
    let aligned_150 = resolve_taskbar_docked_placement_in_band(
        Some(&tb_150),
        &[mon_150],
        Some(0),
        slot_150.dock_x_frac,
        220.0,
        36.0,
        false,
        564.0,
        354.0,
        None,
        slot_150.is_alt_band,
    );
    assert_eq!(aligned_150.win_x_px, slot_150.slot_rect_px.0);
    assert_eq!(aligned_150.win_y_px, slot_150.slot_rect_px.1);
    assert!(slot_150.slot_rect_px.2 <= tb_150.free_band_x.1);
}

#[test]
fn resolve_taskbar_paw_canvas_is_fixed_across_tabs_and_clamps_capsule_inside_band() {
    let tb = TaskbarGeometry {
        taskbar_rect: (0, 1032, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1470, 1670), // 200pt wide right band
        alt_free_band_x: Some((160, 560)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    let mons = [mon_1080p(100, 48)];

    // Fixed canvas does not take per-tab panel dimensions, so every tab sees the exact same HWND rect
    let (canvas_a, eff_cap_a) =
        resolve_taskbar_paw_canvas(Some(&tb), &mons, Some(0), 0.75, 280.0, false);
    let (canvas_b, eff_cap_b) =
        resolve_taskbar_paw_canvas(Some(&tb), &mons, Some(0), 0.75, 280.0, false);
    assert_eq!(canvas_a.win_x_px, canvas_b.win_x_px);
    assert_eq!(canvas_a.win_y_px, canvas_b.win_y_px);
    assert_eq!(canvas_a.win_w_pt, canvas_b.win_w_pt);
    assert_eq!(canvas_a.win_h_pt, canvas_b.win_h_pt);
    assert!((canvas_a.win_w_pt - 564.0).abs() < 1e-3);
    assert!(canvas_a.win_h_pt >= 396.0);
    assert!(canvas_a.panel_opens_upward);

    // Requesting 280pt in a 200pt right band stays in the right band and clamps eff_cap to 200pt
    assert!((eff_cap_a - 200.0).abs() < 1e-3);
    let tb_tight = TaskbarGeometry {
        taskbar_rect: (0, 1032, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1470, 1670), // 200pt
        alt_free_band_x: Some((160, 280)), // 120pt
        scale_factor_x100: 100,
        auto_hide: false,
    };
    let (tight_canvas, eff_cap_tight) =
        resolve_taskbar_paw_canvas(Some(&tb_tight), &mons, Some(0), 1.0, 280.0, false);
    assert!((eff_cap_tight - 200.0).abs() < 1e-3);
    let cap_center_x = tight_canvas.win_x_px as f32 + tight_canvas.paw_center_x_in_win;
    assert!(
        cap_center_x - eff_cap_tight * 0.5 >= 1470.0 - 1.0
            && cap_center_x + eff_cap_tight * 0.5 <= 1670.0 + 1.0,
        "capsule must stay strictly clamped inside free_band_x: cx={cap_center_x}, w={eff_cap_tight}"
    );

    // prefer_alt_band = true keeps capsule anchored in left alt_free_band_x
    let (alt_canvas, alt_cap_w) =
        resolve_taskbar_paw_canvas(Some(&tb_tight), &mons, Some(0), 0.5, 200.0, true);
    assert!((alt_cap_w - 120.0).abs() < 1e-3);
    let alt_cx = alt_canvas.win_x_px as f32 + alt_canvas.paw_center_x_in_win;
    assert!(alt_cx >= 160.0 && alt_cx <= 280.0);
    assert!((eff_cap_a - eff_cap_b).abs() < 1e-4);
}

#[test]
fn secondary_monitor_taskbar_bands_lookup_placement_canvas_and_impact_slot() {
    let primary_mon = mon_1080p(100, 48);
    let secondary_mon = MonitorWorkArea {
        index: 1,
        work_area: (1920, 0, 3840, 1032),
        scale_factor_x100: 100,
        primary: false,
    };
    let dual_mons = [primary_mon, secondary_mon];
    let tb_primary = win11_taskbar(100, 240.0);

    // 1. Win11 centered secondary taskbar (no TrayNotifyWnd, no Widgets reserve, compact ~84pt clock)
    let sec_rect = (1920, 1032, 3840, 1080);
    let sec_children_win11 = ProbedTaskbarChildren {
        has_xaml_bridge: true,
        ..Default::default()
    };
    let (sec_free, sec_alt) = compute_taskbar_free_bands_for(
        sec_rect,
        TaskbarEdge::Bottom,
        100,
        sec_children_win11,
        true,
        true,
        true,
    );
    // Right limit clears ~84pt clock + 8pt pad (= 3748), much wider than primary's ~220pt tray reserve
    assert_eq!(sec_free.1, 3840 - 84 - 8);
    assert!(
        sec_free.1 - sec_free.0 >= 500,
        "secondary right free band should be generous: {:?}",
        sec_free
    );
    // Left alt band has no 160pt Widgets reserve on secondary
    let sec_left = sec_alt.expect("secondary Win11 centered taskbar should expose left alt band");
    assert_eq!(sec_left.0, 1920 + 16);
    assert!(
        sec_left.1 - sec_left.0 >= 600,
        "secondary left alt band should be generous: {:?}",
        sec_left
    );

    // 2. Secondary taskbar with explicit ClockButton + WorkerW (Win10 style) uses exact clock_rect.0
    let sec_children_clock = ProbedTaskbarChildren {
        clock_btn: Some((3764, 1032, 3840, 1080)),
        worker_w: Some((1968, 1032, 3764, 1080)),
        start_btn: Some((1920, 1032, 1968, 1080)),
        has_xaml_bridge: false,
        ..Default::default()
    };
    let (clock_free, clock_alt) = compute_taskbar_free_bands_for(
        sec_rect,
        TaskbarEdge::Bottom,
        100,
        sec_children_clock,
        false,
        true,
        true,
    );
    assert_eq!(clock_free.1, 3764 - 8);
    assert!(clock_free.1 - clock_free.0 >= 800);
    assert_eq!(clock_alt, None);

    let tb_secondary = TaskbarGeometry {
        taskbar_rect: sec_rect,
        edge: TaskbarEdge::Bottom,
        free_band_x: sec_free,
        alt_free_band_x: sec_alt,
        scale_factor_x100: 100,
        auto_hide: false,
    };

    // 3. taskbar_for_monitor matches each monitor unambiguously (including stacked monitors)
    let all_tbs = [tb_primary, tb_secondary];
    assert_eq!(
        taskbar_for_monitor(&all_tbs, primary_mon.work_area),
        Some(tb_primary)
    );
    assert_eq!(
        taskbar_for_monitor(&all_tbs, secondary_mon.work_area),
        Some(tb_secondary)
    );
    let upper_mon_tb = TaskbarGeometry {
        taskbar_rect: (0, -48, 1920, 0),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1268, 1828),
        alt_free_band_x: Some((16, 652)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    assert!(
        !taskbar_belongs_to_monitor(&upper_mon_tb, primary_mon.work_area),
        "upper monitor's bottom taskbar must not falsely match lower monitor's top edge"
    );
    assert!(taskbar_belongs_to_monitor(&upper_mon_tb, (0, -1080, 1920, -48)));

    // 4. resolve_taskbar_slot_for_impact on secondary monitor (index 1, x: 1920..3840)
    assert!(taskbar_has_available_space(&tb_secondary, secondary_mon.work_area));
    let sec_right_mid = (sec_free.0 + sec_free.1) / 2;
    let slot_r = resolve_taskbar_slot_for_impact(
        &tb_secondary,
        secondary_mon.work_area,
        sec_right_mid,
        220.0,
        36.0,
        36.0,
    )
    .expect("secondary right free band should accept impact");
    assert!(!slot_r.is_alt_band);
    assert!(slot_r.slot_rect_px.0 >= sec_free.0 && slot_r.slot_rect_px.2 <= sec_free.1);

    let aligned_r = resolve_taskbar_docked_placement_in_band(
        Some(&tb_secondary),
        &dual_mons,
        Some(1),
        slot_r.dock_x_frac,
        220.0,
        36.0,
        false,
        564.0,
        354.0,
        None,
        slot_r.is_alt_band,
    );
    assert_eq!(aligned_r.resolved_monitor, 1);
    assert_eq!(aligned_r.win_x_px, slot_r.slot_rect_px.0);
    assert_eq!(aligned_r.win_y_px, slot_r.slot_rect_px.1);
    assert!(aligned_r.win_x_px >= 1920 && aligned_r.win_x_px + 220 <= 3840);
    assert!(aligned_r.win_y_px >= 1032 && aligned_r.win_y_px + 36 <= 1080);

    let sec_left_mid = (sec_left.0 + sec_left.1) / 2;
    let slot_l = resolve_taskbar_slot_for_impact(
        &tb_secondary,
        secondary_mon.work_area,
        sec_left_mid,
        220.0,
        36.0,
        36.0,
    )
    .expect("secondary left alt band should accept impact");
    assert!(slot_l.is_alt_band);
    assert!(slot_l.slot_rect_px.0 >= sec_left.0 && slot_l.slot_rect_px.2 <= sec_left.1);

    // 5. resolve_taskbar_paw_canvas on secondary monitor (both right band and left alt band)
    let (sec_canvas_r, eff_w_r) = resolve_taskbar_paw_canvas(
        Some(&tb_secondary),
        &dual_mons,
        Some(1),
        slot_r.dock_x_frac,
        220.0,
        false,
    );
    assert_eq!(sec_canvas_r.resolved_monitor, 1);
    assert!(sec_canvas_r.panel_opens_upward);
    assert!((eff_w_r - 220.0).abs() < 1e-3);
    let cx_r = sec_canvas_r.win_x_px as f32 + sec_canvas_r.paw_center_x_in_win;
    assert!(cx_r - eff_w_r * 0.5 >= sec_free.0 as f32 - 1.0);
    assert!(cx_r + eff_w_r * 0.5 <= sec_free.1 as f32 + 1.0);
    assert!(sec_canvas_r.win_x_px >= 1920 && sec_canvas_r.win_x_px + 564 <= 3840);

    let (sec_canvas_l, eff_w_l) = resolve_taskbar_paw_canvas(
        Some(&tb_secondary),
        &dual_mons,
        Some(1),
        slot_l.dock_x_frac,
        220.0,
        true,
    );
    assert_eq!(sec_canvas_l.resolved_monitor, 1);
    assert!((eff_w_l - 220.0).abs() < 1e-3);
    let cx_l = sec_canvas_l.win_x_px as f32 + sec_canvas_l.paw_center_x_in_win;
    assert!(cx_l - eff_w_l * 0.5 >= sec_left.0 as f32 - 1.0);
    assert!(cx_l + eff_w_l * 0.5 <= sec_left.1 as f32 + 1.0);
}

#[test]
fn narrow_taskbar_on_hidpi_never_panics_in_free_band_computation() {
    // tb_w = 24, scale = 200% (ppp = 2.0, pad_px = 16, 2 * pad_px = 32 > tb_w)
    let children = ProbedTaskbarChildren {
        has_xaml_bridge: true,
        ..Default::default()
    };
    let (band, alt) = compute_taskbar_free_bands_for(
        (0, 1032, 24, 1080),
        TaskbarEdge::Bottom,
        200,
        children,
        true,
        true,
        false,
    );
    assert_eq!(band, (0, 24));
    assert_eq!(alt, None);

    // Also cover 300%-400% HiDPI transient tiny widths across both Win10/Win11 layouts
    for scale in [200, 300, 400] {
        for width in [0, 16, 24, 32, 48, 64] {
            let (b, _) = compute_taskbar_free_bands_for(
                (100, 1000, 100 + width, 1048),
                TaskbarEdge::Bottom,
                scale,
                children,
                true,
                false,
                true,
            );
            assert!(b.0 <= b.1);
        }
    }
}
