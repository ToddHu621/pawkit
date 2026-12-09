use crate::config::{Activity, Personality};
use crate::pet::behavior::*;
use crate::shell::native_stage::{desktop_stroll_limits, resolved_cat_screen_anchor};
use std::collections::BTreeSet;

fn seated_at(seed: u64, x: f64) -> Behavior {
    let mut pet = Behavior::new(seed, Personality::Gentle);
    pet.automatic = false;
    pet.x = x;
    pet.target_x = x;
    pet.enter_rest(Activity::FrontSit);
    pet
}

#[test]
fn desktop_stroll_from_either_edge_can_use_the_whole_monitor_and_varies_distance() {
    for (work_area, ppp, origin_x) in [
        ((0, 0, 1920, 1040), 1.0, 1100.0),
        ((-2560, 0, 0, 1400), 1.25, -890.0),
        ((1920, -150, 3200, 880), 0.65, 2490.0),
    ] {
        let (lo, hi) = desktop_stroll_limits(origin_x, ppp, work_area);
        for &from_left in &[false, true] {
            let x = if from_left { lo } else { hi };
            let to = if from_left { hi } else { lo };
            let mut distances = BTreeSet::new();
            for seed in 0..96 {
                let mut pet = seated_at(seed, x);
                pet.set_stroll_limits(Some((lo, hi)));
                pet.request(Activity::Stroll);
                assert!((lo..=hi).contains(&pet.target_x));
                let distance = (pet.target_x - x).abs();
                assert!(distance >= STROLL_MIN_DISTANCE - 1e-8);
                distances.insert(distance.round() as i32);
            }
            assert!(distances.len() > 10);
            assert!(distances.contains(&((hi - lo).round() as i32)));

            // Exercise long routes with the same physical coordinate conversion the
            // native viewport uses, including when the desktop has negative origin.
            let mut pet = seated_at(3, x);
            pet.set_stroll_limits(Some((lo, hi)));
            pet.request(Activity::Stroll);
            pet.target_x = to;
            let mut last = pet.x;
            let mut moving_frames = 0;
            for _ in 0..6000 {
                pet.advance(1.0 / 60.0);
                let step = pet.x - last;
                assert!(step.abs() <= 1.5);
                assert!(step * if from_left { 1.0 } else { -1.0 } >= -1e-7);
                let (visible_x, _) = resolved_cat_screen_anchor(
                    Some([origin_x, 0.0]), pet.x as f32, false, ppp, work_area,
                );
                assert_eq!(visible_x, origin_x.round() as i32 + (pet.x as f32 * ppp).round() as i32);
                if step.abs() > 1e-7 {
                    moving_frames += 1;
                }
                last = pet.x;
                if pet.phase == Phase::Rest {
                    break;
                }
            }
            assert_eq!(pet.phase, Phase::Rest);
            assert_eq!(pet.x, to);
            assert_eq!(pet.stroll_legs, 1);
            assert!(moving_frames >= 600);
        }
    }
}

#[test]
fn desktop_stroll_does_not_walk_when_the_display_has_no_room() {
    let mut pet = seated_at(4, 350.0);
    let limits = desktop_stroll_limits(-230.0, 1.0, (0, 0, 240, 800));
    assert_eq!(limits, (350.0, 350.0));
    pet.set_stroll_limits(Some(limits));
    pet.request(Activity::Stroll);
    pet.advance(8.0);
    assert_eq!(pet.x, 350.0);
    assert_eq!(pet.stroll_legs, 0);
    assert_eq!(pet.phase, Phase::Rest);
}

#[test]
fn a_new_desktop_stroll_limit_brakes_before_reversing_and_keeps_station_targets() {
    let mut pet = seated_at(1, 680.0);
    pet.set_stroll_limits(Some((680.0, 1360.0)));
    pet.request(Activity::Stroll);
    for _ in 0..260 {
        pet.advance(1.0 / 60.0);
        if pet.phase == Phase::Walking && pet.walk_stage == WalkStage::Cruising {
            break;
        }
    }
    assert_eq!(pet.phase, Phase::Walking);
    let at_change = pet.x;
    pet.set_stroll_limits(Some((-500.0, at_change - 16.0)));
    assert_eq!(pet.phase, Phase::Arriving);
    assert_eq!(pet.x, at_change);
    assert_eq!(pet.speed, 0.0);
    pet.advance(40.0);
    assert_eq!(pet.phase, Phase::Rest);
    assert!(pet.x < at_change - 16.0);

    // The bowl still lives at the same world station after a stroll outside
    // the old 130..670 range, and the first step back cannot teleport there.
    let mut pet = seated_at(5, -600.0);
    pet.set_stroll_limits(Some((-820.0, 990.0)));
    pet.request(Activity::Drink);
    assert_eq!(pet.target_x, WATER_STATION_X);
    for _ in 0..320 {
        let x = pet.x;
        pet.advance(1.0 / 60.0);
        assert!((pet.x - x).abs() <= 1.5);
    }
    assert!(pet.x < 130.0 && pet.phase == Phase::Walking);
    pet.advance(40.0);
    assert_eq!(pet.x, WATER_STATION_X);
}

#[test]
fn desktop_prop_redirects_into_the_monitor_without_moving_the_previous_prop() {
    let mut pet = seated_at(7, PLAY_STATION_X);
    pet.enter_rest(Activity::Play);
    pet.desired = Activity::Play;
    pet.bowl_landing_available = true;
    pet.set_prop_limits(Some((732.0, 2328.0)), [false, false, true]);
    pet.request(Activity::Drink);
    assert_eq!(pet.prop_station_x(Activity::Play), PLAY_STATION_X);
    assert_eq!(pet.prop_station_x(Activity::Drink), 732.0);
    assert_eq!(pet.prop_station_x(Activity::Eat), EAT_STATION_X);
    assert_eq!(pet.target_x, 732.0);
    let mut walked_inward = false;
    for _ in 0..650 {
        let old_x = pet.x;
        pet.advance(1.0 / 60.0);
        assert!(pet.x >= old_x - 0.0001);
        walked_inward |= pet.x - old_x > 0.05;
        if pet.drinking_active {
            break;
        }
    }
    assert!(walked_inward && pet.drinking_active);
    assert_eq!(pet.x, 732.0);
    assert!(pet.bowl_landing_at(Activity::Drink).is_some());

    let drink_phase = pet.phase;
    pet.set_prop_limits(Some((800.0, 1500.0)), [false, true, false]);
    pet.request_drink(None);
    assert_eq!(pet.prop_station_x(Activity::Drink), 732.0);
    assert_eq!(pet.phase, drink_phase);
    assert!(pet.drinking_active);
}

#[test]
fn unavailable_autonomous_prop_actions_wait_for_a_reachable_station() {
    let mut pet = seated_at(19, 735.0);
    pet.desired = Activity::FrontSit;
    pet.set_prop_limits(Some((760.0, 720.0)), [false; 3]);
    pet.chain_queue.push_back(ChainStep::Activity(Activity::Drink));
    pet.auto_rest_remaining = 0.0;
    assert!(!pet.dispatch_next_chain_step());
    assert!(pet.chain_queue.is_empty());
    assert!(pet.auto_rest_remaining > 0.0);
    assert_eq!((pet.current, pet.desired, pet.phase, pet.target_x),
        (Activity::FrontSit, Activity::FrontSit, Phase::Rest, 735.0));
    for _ in 0..128 {
        assert!(!matches!(pet.pick_next_activity(), Activity::Drink | Activity::Eat | Activity::Play));
    }
    assert!(pet.drink_pending.is_none());
}

#[test]
fn bed_uses_a_station_inside_the_active_desktop() {
    let mut pet = seated_at(20, 850.0);
    pet.set_use_bed_prop(true);
    pet.set_stroll_limits(Some((820.0, 1870.0)));
    pet.set_prop_limits(Some((820.0, 1870.0)), [false; 3]);
    pet.request_for_secs(Activity::BedSleep, 1500);
    assert_eq!(pet.prop_station_x(Activity::BedSleep), 820.0);
    assert_eq!(pet.target_x, 820.0);
    pet.advance(8.0);
    assert_eq!(pet.current, Activity::BedSleep);
    assert_eq!(pet.x, 820.0);
    assert!(pet.on_bed_level());
    pet.request_gesture(true);
    assert_eq!(pet.target_x, 1005.0);
}

#[test]
fn desktop_prop_routes_inward_for_a_short_step_or_performs_in_place() {
    let mut pet = seated_at(8, 735.0);
    pet.set_prop_limits(Some((732.0, 1500.0)), [false; 3]);
    pet.request(Activity::Play);
    assert_eq!(pet.prop_station_x(Activity::Play), 759.0);
    assert_eq!(pet.target_x, 759.0);

    let mut pet = seated_at(8, 735.0);
    pet.set_prop_limits(Some((732.0, 745.0)), [false; 3]);
    pet.request_drink(None);
    assert_eq!(pet.prop_station_x(Activity::Drink), 735.0);
    assert!(pet.drinking_active);
    assert_eq!(pet.x, 735.0);

    let mut pet = seated_at(8, 735.0);
    pet.set_prop_limits(Some((760.0, 720.0)), [false; 3]);
    pet.request(Activity::Play);
    pet.request_drink(None);
    assert_eq!(pet.phase, Phase::Rest);
    assert_eq!(pet.current, Activity::FrontSit);
    assert_eq!(pet.prop_station_x(Activity::Play), PLAY_STATION_X);
    assert_eq!(pet.prop_station_x(Activity::Drink), WATER_STATION_X);
}

#[test]
fn autonomous_non_prop_activities_respect_desktop_stroll_limits() {
    // Cat seated near the right edge of the screen with `stroll_limits.hi` tighter than
    // legacy hardcoded resting spots (445 / 500 / 590 / 610).
    let (lo, hi) = (-600.0, 380.0);
    for activity in [
        Activity::FrontSit,
        Activity::Crouch,
        Activity::GroundSleep,
        Activity::Roll,
    ] {
        for seed in 0..16 {
            let mut pet = seated_at(seed, 300.0);
            pet.set_stroll_limits(Some((lo, hi)));
            pet.request(activity);
            assert!(
                (lo..=hi).contains(&pet.target_x),
                "{activity:?} targeted {} outside ({lo}..={hi})",
                pet.target_x
            );
            for _ in 0..1200 {
                pet.advance(1.0 / 60.0);
                assert!(
                    pet.x >= lo - 0.01 && pet.x <= hi + 0.01,
                    "{activity:?} walked to {} outside ({lo}..={hi})",
                    pet.x
                );
            }
        }
    }

    // Shrinking limits mid-walk toward a non-prop resting pose clamps ahead targets or brakes immediately.
    let mut pet = seated_at(1, 200.0);
    pet.set_stroll_limits(Some((0.0, 700.0)));
    pet.request(Activity::Roll);
    assert_eq!(pet.target_x, 610.0);
    for _ in 0..240 {
        pet.advance(1.0 / 60.0);
        if pet.phase == Phase::Walking && pet.x > 300.0 {
            break;
        }
    }
    assert_eq!(pet.phase, Phase::Walking);
    let clamped_ahead = pet.x + 45.0;
    pet.set_stroll_limits(Some((0.0, clamped_ahead)));
    assert_eq!(pet.target_x, clamped_ahead);
    let at_change = pet.x;
    pet.set_stroll_limits(Some((0.0, at_change - 10.0)));
    assert_eq!(pet.phase, Phase::Arriving);
    assert_eq!(pet.x, at_change);
    assert_eq!(pet.speed, 0.0);
}
