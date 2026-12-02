pub mod bag_chase;
pub mod behavior;
pub mod jb6_book;
pub mod landmarks;
pub mod office;
pub mod petpack;
pub mod petting;
pub mod window_perch;
pub mod touch_deform;

#[cfg(test)]
mod tests {
    use crate::behavior::{Behavior, Phase, StageEvaluator};
    use crate::jb6_book::Jb6Atlas;
    use crate::petting::Petting;
    use pawkit_core::{Activity, AssetPaths, Personality};

    #[test]
    fn all_eight_activities_reachable_and_stroll_invariants_hold() {
        let mut manual = Behavior::new(93, Personality::Gentle);
        manual.automatic = false;

        for act in Activity::ALL {
            manual.request(act);
            for _ in 0..20_000 {
                if manual.phase == Phase::Rest && manual.current == act {
                    break;
                }
                let old_x = manual.x;
                manual.advance(1.0 / 60.0);
                assert!(
                    (manual.x - old_x).abs() <= 1.6,
                    "单帧位移不应跳变: delta={}",
                    (manual.x - old_x).abs()
                );
                assert!(
                    (130.0..=670.0).contains(&manual.x),
                    "进宝走出舞台安全边界: {}",
                    manual.x
                );
            }
            assert_eq!(manual.phase, Phase::Rest);
            assert_eq!(manual.current, act);
        }

        // 验证散步：2~3 段走走停停，匀速巡航丝滑自然，中途改指令平滑刹车不跳变
        for seed in 0..8 {
            let mut stroll = Behavior::new(seed, Personality::Gentle);
            stroll.automatic = false;
            // 先收敛到静止态再测试完整散步轮次
            for _ in 0..5_000 {
                if stroll.phase == Phase::Rest {
                    break;
                }
                stroll.advance(1.0 / 60.0);
            }
            stroll.stroll_legs = 0;
            stroll.stroll_stops = 0;
            stroll.request(Activity::Stroll);
            let mut max_speed = 0.0f64;
            for _ in 0..20_000 {
                if stroll.phase == Phase::Rest && stroll.current == Activity::Stroll {
                    break;
                }
                stroll.advance(1.0 / 60.0);
                max_speed = max_speed.max(stroll.speed);
            }
            assert_eq!(stroll.phase, Phase::Rest);
            assert_eq!(stroll.stroll_legs, 1, "一次只走一段散步并停顿，不再连续往返多趟");
            assert_eq!(stroll.stroll_stops, 1);
            assert!(max_speed <= 62.5 && max_speed >= 45.0);
        }

        let mut interrupted = Behavior::new(17, Personality::Gentle);
        interrupted.automatic = false;
        for _ in 0..5_000 {
            if interrupted.phase == Phase::Rest {
                break;
            }
            interrupted.advance(1.0 / 60.0);
        }
        interrupted.request(Activity::Stroll);
        let mut guard = 0;
        while (interrupted.phase != Phase::Walking || interrupted.speed < 20.0) && guard < 20_000 {
            interrupted.advance(1.0 / 60.0);
            guard += 1;
        }
        assert_eq!(interrupted.phase, Phase::Walking);
        let speed_before = interrupted.speed;
        interrupted.request(Activity::Eat);
        assert!(
            (interrupted.speed - speed_before).abs() < 0.0001,
            "半途换目标不应瞬时清零速度"
        );
    }

    #[test]
    fn autonomous_random_behavior_cycles_naturally_without_fixed_schedule() {
        let mut auto_pet = Behavior::new(2026, Personality::Playful);
        auto_pet.automatic = true;
        let mut visited = std::collections::HashSet::new();
        visited.insert(auto_pet.current);
        let mut prev_rest = auto_pet.current;

        // 模拟运行 2 小时（7200 秒），验证自动随机切换多种日常活动且不连续重复同一状态
        for _ in 0..(7200 * 10) {
            let was_rest = auto_pet.phase == Phase::Rest;
            auto_pet.advance(0.1);
            if !was_rest && auto_pet.phase == Phase::Rest {
                assert_ne!(
                    auto_pet.current, prev_rest,
                    "自动随机陪伴不应连续两次落入完全相同的活动"
                );
                prev_rest = auto_pet.current;
                visited.insert(auto_pet.current);
            }
        }
        assert!(
            auto_pet.auto_transitions >= 12,
            "2 小时内应自然发生多次随机活动切换，实际 {}",
            auto_pet.auto_transitions
        );
        assert!(
            visited.len() >= 5,
            "随机状态应覆盖丰富多样的动作，实际覆盖 {:?}",
            visited
        );
    }

    #[test]
    fn no_click_petting_and_bidirectional_walk() {
        let mut pet = Petting::default();
        pet.update([120.0, 120.0], true, true, false, 0.1);
        assert!(pet.engaged && pet.head);
        pet.update([120.0, 180.0], true, false, false, 0.4);
        assert!(pet.engaged && !pet.head);
        pet.update([500.0, 500.0], false, false, false, 0.5);
        assert!(!pet.engaged);
        pet.update([120.0, 120.0], true, true, true, 0.5);
        assert!(!pet.engaged, "拖拽窗口时不应误触发抚摸");

        let paths = AssetPaths::discover().expect("应能自动发现进宝 assets 目录");
        let atlas = Jb6Atlas::load(&paths).expect("原生动图画格图集应正常加载");
        assert_eq!(atlas.total_frames, 206 + crate::window_perch::FRAME_COUNT + crate::window_perch::CLIMB_FRAMES);
        assert!(
            atlas.water_bowl.is_some(),
            "应自动加载独立静止水碗道具 water_bowl.png"
        );

        for (clip, period) in [
            ("frontsit", 24.0),
            ("eat", 36.0),
            ("play", 38.0),
            ("roll", 36.0),
        ] {
            let (a1, b1, t1) = atlas.clips[clip].sample(period - 0.00001, false, false);
            let end = a1 as f64 + (b1 as f64 - a1 as f64) * t1;
            let (a2, b2, t2) = atlas.clips[clip].sample(0.00001, false, false);
            let start = a2 as f64 + (b2 as f64 - a2 as f64) * t2;
            assert!((end - start).abs() < 0.001, "{clip} 循环边界应无缝衔接");
        }

        let mut b = Behavior::new(47, Personality::Gentle);
        b.automatic = false;
        // 收敛到 FrontSit 以检验头部坐标命中与双向行走桥接
        b.request(Activity::FrontSit);
        let mut stage = StageEvaluator::new(atlas, b);
        for _ in 0..1200 {
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit {
                break;
            }
            stage.step_frame(1.0 / 60.0, None, false);
        }

        let face = stage.atlas.key_frame("frontsit", 0, false).landmark.face;
        let head_pt = [
            stage.behavior.x - 160.0 + face[0] as f64 * 1.25,
            stage.behavior.y - 300.0 + (face[1] as f64 - 12.0) * 1.25,
        ];
        let (near, is_head) = stage.near_cat(head_pt);
        assert!(near && is_head, "应准确命中进宝额头区域");
        assert_eq!(stage.near_cat([899.0, 0.0]), (false, false), "透明空白区不应命中");

        // 完整验证向左走回猫窝 (BedSleep) -> 向右走去玩球 (Play) -> 散步 (Stroll) 的连续过渡
        for target in [Activity::BedSleep, Activity::Play, Activity::Eat, Activity::Stroll] {
            stage.behavior.request(target);
            for _ in 0..4000 {
                stage.step_frame(1.0 / 60.0, None, false);
                if stage.behavior.phase == Phase::Rest && stage.behavior.current == target {
                    break;
                }
            }
            assert_eq!(stage.behavior.current, target);
        }
    }
}
