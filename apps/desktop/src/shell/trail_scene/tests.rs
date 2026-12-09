use super::*;

#[test]
fn footprint_crossing_a_tile_border_invalidates_both_tiles_only() {
    let mut scene = TrailScene::default();
    scene.segment(
        TrailSurface::Ground,
        [251.0, 80.0],
        [258.0, 80.0],
        BOTH,
        1.0,
        0.0,
        true,
        false,
    );
    let first = scene.revision();
    assert_eq!(
        scene.ground_tiles().collect::<Vec<_>>(),
        [([0, 0], first), ([1, 0], first)]
    );
    scene.segment(
        TrailSurface::Ground,
        [520.0, 80.0],
        [535.0, 80.0],
        BOTH,
        1.0,
        1.0,
        true,
        false,
    );
    assert_eq!(
        scene.ground_tiles().collect::<Vec<_>>(),
        [([0, 0], first), ([1, 0], first), ([2, 0], scene.revision())]
    );
}

const BOTH: TrailStyle = TrailStyle {
    paws: true,
    garden: true,
};
const FLOWERS: TrailStyle = TrailStyle {
    paws: false,
    garden: true,
};

const PAWS: TrailStyle = TrailStyle {
    paws: true,
    garden: false,
};

#[test]
fn stationary_paths_expire_while_the_cat_walks_elsewhere_on_the_same_display() {
    for reduced in [true, false] {
        let mut scene = TrailScene::default();
        let ground = TrailSurface::Ground;
        scene.segment(
            ground,
            [249., 30.],
            [265., 30.],
            PAWS,
            1.,
            0.,
            reduced,
            false,
        );
        let first_revision = scene.revision();
        // The other route shares one raster tile, but never touches the original footprints.
        scene.segment(
            ground,
            [270., 65.],
            [300., 65.],
            PAWS,
            1.,
            4.,
            reduced,
            false,
        );
        scene.segment(
            ground,
            [300., 65.],
            [302., 65.],
            PAWS,
            1.,
            7.,
            reduced,
            false,
        );
        assert_eq!(scene.next_print_expiry(), Some(8.));
        scene.expire_prints(8.);
        let alive = &scene.prints[ground.index()];
        assert!(alive.buckets.values().flatten().all(|p| p.anchor[1] == 65.));
        assert_eq!(alive.paths.len(), 1);
        assert_eq!(scene.next_print_expiry(), Some(15.));
        assert_eq!(
            scene.ground_tiles().collect::<Vec<_>>(),
            [([1, 0], scene.revision())]
        );
        assert!(scene.revision() > first_revision);
        scene.expire_prints(15.);
        assert!(scene.is_empty());
        assert_eq!(scene.next_print_expiry(), None);
        assert_eq!(scene.ground_tiles().count(), 0);
    }
}

#[test]
fn returning_removes_only_traversed_prints_on_the_same_path() {
    let surface = TrailSurface::Ground;
    for (a, b) in [(0.0, 120.0), (120.0, 0.0)] {
        let mut scene = TrailScene::default();
        scene.segment(surface, [a, 50.0], [b, 50.0], PAWS, 1.0, 0.0, true, false);
        scene.segment(surface, [a, 0.0], [b, 0.0], PAWS, 1.0, 0.5, true, false);
        scene.break_path(); // The cat sat down at the far end before turning.
        scene.segment(surface, [b, 0.0], [60.0, 0.0], PAWS, 1.0, 1.0, true, true);
        let prints = &scene.prints[surface.index()];
        let anchors: Vec<_> = prints
            .buckets
            .values()
            .flatten()
            .map(|p| p.anchor)
            .collect();
        assert_eq!(anchors.iter().filter(|p| p[1] == 50.0).count(), 7);
        assert!(anchors.iter().any(|p| p[1] == 0.0));
        assert!(anchors
            .iter()
            .filter(|p| p[1] == 0.0)
            .all(|p| (p[0] - 60.0) * (b - a) < 0.0));
        scene.segment(surface, [60.0, 0.0], [a, 0.0], PAWS, 1.0, 1.5, true, true);
        scene.segment(surface, [a, 90.0], [b, 90.0], PAWS, 1.0, 2.0, true, true);
        assert!(scene.prints[surface.index()]
            .buckets
            .values()
            .flatten()
            .all(|p| p.anchor[1] == 50.0));
    }
}

#[test]
fn a_turn_between_footfalls_erases_the_path_up_to_the_start_even_after_a_pause() {
    for scale in [0.4, 1.0, 1.5] {
        for direction in [[1.0, 0.0], [-0.8, 0.6]] {
            for distance in [5, 18, 35, 38, 51, 119] {
                for pause in [false, true] {
                    let mut scene = TrailScene::default();
                    let ground = TrailSurface::Ground;
                    let point = |i: i32| [i as f32 * direction[0], i as f32 * direction[1]];
                    let walk = |s: &mut TrailScene, a, b| {
                        s.segment(ground, point(a), point(b), PAWS, scale, 1., true, false)
                    };
                    for i in 0..distance {
                        walk(&mut scene, i, i + 1);
                    }
                    if pause {
                        scene.break_path();
                    }
                    for i in (1..=distance).rev() {
                        walk(&mut scene, i, i - 1);
                    }
                    assert!(
                        scene.is_empty(),
                        "{distance}, {scale}, {direction:?}, {pause}"
                    );
                    assert_eq!(scene.ground_tiles().count(), 0);
                }
            }
        }
    }
}

#[test]
fn a_step_past_the_start_leaves_prints_only_on_fresh_ground() {
    let mut scene = TrailScene::default();
    let ground = TrailSurface::Ground;
    scene.segment(ground, [0., 0.], [38., 0.], PAWS, 1., 0., true, false);
    scene.break_path();
    scene.segment(ground, [38., 0.], [-40., 0.], PAWS, 1., 1., true, false);
    let prints = &scene.prints[ground.index()];
    let mut anchors = prints.buckets.values().flatten().map(|p| p.anchor[0]);
    assert!(anchors.next().is_some_and(|x| x < 0.));
    assert!(anchors.all(|x| x < 0.));
}

#[test]
fn free_walk_recognizes_the_same_track_in_the_opposite_direction() {
    let mut scene = TrailScene::default();
    let ground = TrailSurface::Ground;
    scene.segment(
        ground,
        [0.0, 80.0],
        [120.0, 80.0],
        PAWS,
        1.0,
        0.0,
        false,
        false,
    );
    scene.break_path();
    scene.segment(
        ground,
        [120.0, 80.0],
        [0.0, 80.0],
        PAWS,
        1.0,
        1.0,
        false,
        false,
    );
    assert!(scene.bounds(ground).is_none());
    assert_eq!(scene.ground_tiles().count(), 0);
}

#[test]
fn motion_extends_the_trail_but_standing_still_allows_cleanup_without_erasing_the_garden() {
    let mut scene = TrailScene::default();
    let top = TrailSurface::Top;
    scene.segment(top, [0., 0.], [100., 0.], BOTH, 1., 0., true, false);
    scene.segment(top, [100., 0.], [101., 0.], BOTH, 1., 6., true, false);
    scene.segment(
        TrailSurface::Ground,
        [249., 32.],
        [264., 32.],
        BOTH,
        1.,
        7.,
        true,
        false,
    );
    scene.segment(top, [101., 0.], [110., 0.], BOTH, 1., 8., true, false);
    scene.segment(top, [110., 0.], [110., 0.], BOTH, 1., 12., true, false);
    let garden = scene.garden.intervals.clone();
    let tile_revision = scene.ground_tiles().next().unwrap().1;
    assert_eq!(scene.next_print_expiry(), Some(14.));
    scene.expire_prints(14.);
    assert_eq!(scene.next_print_expiry(), Some(15.));
    scene.expire_prints(15.);
    assert_eq!(scene.ground_tiles().count(), 0);
    assert!(scene.prints[top.index()].bounds.is_some());
    assert_eq!(scene.next_print_expiry(), Some(16.));
    scene.expire_prints(16.);
    assert!(scene.prints[top.index()].bounds.is_none());
    assert_eq!(scene.next_print_expiry(), None);
    assert_eq!(scene.garden.intervals, garden);
    scene.segment(
        TrailSurface::Ground,
        [249., 32.],
        [264., 32.],
        BOTH,
        1.,
        17.,
        true,
        false,
    );
    assert!(scene.ground_tiles().all(|(_, rev)| rev > tile_revision));
}

fn walk(scene: &mut TrailScene, start: f32, end: f32, at: f64) {
    scene.segment(
        TrailSurface::Top,
        [start, 0.0],
        [end, 0.0],
        FLOWERS,
        1.0,
        at,
        false,
        false,
    );
}

fn pixels(scene: &TrailScene, dpi: f32, dark: bool, reduced: bool, time: f64) -> Vec<u32> {
    scene.render(
        TrailSurface::Top,
        [0.0, -30.0],
        (200.0 * dpi) as u32,
        (43.0 * dpi) as u32,
        dpi,
        dark,
        reduced,
        time,
    )
}

#[test]
fn disjoint_segments_clip_fringe_and_do_not_bridge_reposition() {
    let mut scene = TrailScene::default();
    walk(&mut scene, 17.0, 44.0, 1.0);
    walk(&mut scene, 110.0, 72.0, 2.0);
    assert_eq!(scene.garden.intervals, [(17.0, 44.0), (72.0, 110.0)]);
    let ink = pixels(&scene, 1.0, false, false, 4.0);
    assert!(ink.iter().any(|p| *p != 0));
    for row in ink.chunks(200) {
        assert!(row
            .iter()
            .enumerate()
            .all(|(x, p)| (17..44).contains(&x) || (72..110).contains(&x) || *p == 0));
    }
    walk(&mut scene, 44.0, 72.0, 5.0);
    assert_eq!(scene.garden.intervals, [(17.0, 110.0)]);
}

#[test]
fn garden_is_rooted_on_top_only_and_repeated_visits_do_not_stack_prints() {
    let mut scene = TrailScene::default();
    for side in [
        TrailSurface::Ground,
        TrailSurface::Left,
        TrailSurface::Right,
    ] {
        scene.segment(side, [3.0, 12.0], [92.0, 79.0], BOTH, 1.0, 0.0, true, false);
        assert!(scene.bounds(side).is_some());
        assert!(scene.garden.intervals.is_empty());
    }
    let top = TrailSurface::Top;
    scene.segment(top, [1.0, 0.0], [83.0, 0.0], BOTH, 1.0, 0.0, true, false);
    let paws = |scene: &TrailScene| {
        scene.prints[top.index()]
            .buckets
            .values()
            .map(Vec::len)
            .sum::<usize>()
    };
    let initial = paws(&scene);
    assert!(initial > 0);
    for n in 0..80 {
        scene.break_path();
        scene.segment(
            top,
            [1.0, 0.0],
            [83.0, 0.0],
            BOTH,
            1.0,
            1.0 + f64::from(n),
            true,
            false,
        );
    }
    assert_eq!(paws(&scene), initial);
    scene.set_style(TrailStyle {
        paws: true,
        garden: false,
    });
    assert!(scene.garden.intervals.is_empty());
    assert_eq!(paws(&scene), initial);
    scene.set_style(Default::default());
    assert!(scene.is_empty());
}

#[test]
fn growth_finishes_and_revisit_only_moves_local_mature_clumps() {
    let mut scene = TrailScene::default();
    walk(&mut scene, 0.0, 188.0, 2.0);
    let count = scene.garden.clumps.len();
    assert_eq!(count, 10);
    assert!(scene.animating(2.49));
    assert!(!scene.animating(2.51));
    let mature = pixels(&scene, 1.0, false, false, 3.0);
    assert_ne!(pixels(&scene, 1.0, false, false, 2.15), mature);
    assert_eq!(mature, pixels(&scene, 1.0, false, false, 99.0));
    scene.break_path();
    walk(&mut scene, 58.0, 49.0, 4.0);
    assert_eq!(scene.garden.clumps.len(), count);
    let flexed = pixels(&scene, 1.0, false, false, 4.1);
    assert_ne!(flexed, mature);
    for (a, b) in mature.chunks(200).zip(flexed.chunks(200)) {
        assert_eq!(&a[110..], &b[110..]);
    }
    assert_eq!(pixels(&scene, 1.0, false, false, 5.0), mature);
    assert!(!scene.animating(5.0));
}

#[test]
fn reduced_motion_and_dpi_and_premultiplied_pixels() {
    let mut scene = TrailScene::default();
    scene.segment(
        TrailSurface::Top,
        [3.0, 0.0],
        [173.0, 0.0],
        BOTH,
        1.0,
        8.0,
        true,
        false,
    );
    assert!(!scene.animating(8.0));
    for dpi in [1.0, 1.25, 1.5] {
        for dark in [false, true] {
            let ready = pixels(&scene, dpi, dark, true, 8.0);
            assert_eq!(ready, pixels(&scene, dpi, dark, true, 200.0));
            assert_eq!(ready.len(), (200.0 * dpi) as usize * (43.0 * dpi) as usize);
            assert!(ready.iter().any(|v| v >> 24 == 255));
            assert!(ready.iter().all(|v| {
                let [b, g, r, a] = v.to_le_bytes();
                b <= a && g <= a && r <= a
            }));
        }
        assert_ne!(
            pixels(&scene, dpi, true, true, 8.0),
            pixels(&scene, dpi, false, true, 8.0)
        );
    }
}

#[test]
fn stationary_or_broken_contacts_do_not_sow_or_stamp() {
    let mut scene = TrailScene::default();
    for (pos, scale) in [([12.0, 0.0], 1.0), ([12.0, 0.0], 1.0), ([70.0, 0.0], 0.4)] {
        scene.sample(TrailSurface::Top, pos, BOTH, scale, 2.0, false, false);
    }
    assert!(scene.is_empty());
    scene.break_path();
    scene.sample(
        TrailSurface::Top,
        [153.0, 0.0],
        BOTH,
        0.4,
        3.0,
        false,
        false,
    );
    assert!(scene.is_empty());
}

#[test]
fn paused_right_to_left_rail_walk_keeps_earlier_pawprints_alive_across_pause() {
    let mut scene = TrailScene::default();
    let top = TrailSurface::Top;
    // Cat starts walking right-to-left near the right corner.
    scene.segment(top, [970.0, 0.0], [720.0, 0.0], BOTH, 1.0, 0.0, true, false);
    // Transient rail pause (e.g. tooltip or screenshot overlay) lasts 5 seconds, calling touch_active_path instead of break_path.
    scene.touch_active_path(5.0);
    // Walk resumes continuously to the left end over another 6 seconds (total 11s > PRINT_IDLE_SECONDS).
    scene.segment(top, [720.0, 0.0], [100.0, 0.0], BOTH, 1.0, 11.0, true, false);
    scene.expire_prints(11.0);
    let anchors: Vec<f32> = scene.prints[top.index()]
        .buckets
        .values()
        .flatten()
        .map(|p| p.anchor[0])
        .collect();
    assert!(
        anchors.iter().any(|&x| x > 900.0),
        "right-edge starting pawprints must stay alive until the whole rail walk finishes"
    );
    assert!(anchors.iter().any(|&x| x < 150.0));
}
