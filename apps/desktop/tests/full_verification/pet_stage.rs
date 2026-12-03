//! 桌宠舞台、动作步态、抚摸悬停、贴边缩放、抽屉气泡与运行态集成验收测试（拆分为 5 个主题子模块）。

#[allow(unused_imports)]
use crate::common::*;

mod motion_and_walk;
mod petting_and_hover;
mod dock_and_zoom;
mod drawers_and_bubbles;
mod showcase_and_runtime;

pub(super) fn opaque_stage_point(stage: &StageEvaluator) -> [f64; 2] {
    let (left, top, right, bottom) = stage.current_mask.opaque_bounds_uv().unwrap();
    let x = stage.behavior.x - 160.0;
    let y = stage.behavior.y - 300.0;
    for v in [0.50, 0.55, 0.45, 0.65, 0.35, 0.75, 0.25] {
        for u in [0.50, 0.60, 0.40, 0.70, 0.30, 0.80, 0.20] {
            let point = [
                x + 320.0 * f64::from(left + (right - left) * u),
                y + 320.0 * f64::from(top + (bottom - top) * v),
            ];
            if stage.near_cat(point).0 {
                return point;
            }
        }
    }
    panic!("未找到猫身上的测试点 {:?}", stage.current_clip_tag());
}

pub(super) fn verify_hover_to_bowls(paths: &AssetPaths) {
    use pawkit::pet::behavior::{WalkStage, EAT_STATION_X, WATER_STATION_X};

    for (activity, station_x, label) in [
        (Activity::Eat, EAT_STATION_X, "eat"),
        (Activity::Drink, WATER_STATION_X, "drink"),
    ] {
        let mut behavior = Behavior::new(117, Personality::Gentle);
        behavior.automatic = false;
        behavior.current = Activity::FrontSit;
        behavior.desired = Activity::FrontSit;
        behavior.phase = Phase::Rest;
        behavior.x = 420.0;
        let mut stage = StageEvaluator::new(Jb6Atlas::load(paths).unwrap(), behavior);

        let advance = |stage: &mut StageEvaluator| {
            let cursor = opaque_stage_point(stage);
            stage.step_frame(1.0 / 60.0, Some(cursor), false);
        };
        stage.behavior.request(Activity::Play);
        for _ in 0..420 {
            advance(&mut stage);
            if stage.behavior.phase == Phase::Walking
                && stage.behavior.walk_stage == WalkStage::Cruising
                && stage.behavior.x > 445.0
            {
                break;
            }
        }
        assert_eq!(stage.behavior.phase, Phase::Walking, "{label}: 未走到巡航阶段");
        assert!(!stage.behavior.facing_left);
        if activity == Activity::Drink {
            stage.trigger_drink();
        } else {
            stage.behavior.request(activity);
        }

        let mut saw_turn = false;
        let mut approached_bowl = false;
        let mut landed = false;
        let mut head_down = false;
        for _ in 0..1100 {
            let before_x = stage.behavior.x;
            advance(&mut stage);
            let b = &stage.behavior;
            assert!((b.x - before_x).abs() <= 1.6, "{label}: 行走衔接时位置跳动");
            if b.is_standing_turning().0 {
                assert!((b.x - before_x).abs() < 1e-6, "{label}: 转身时脚下滑动");
                saw_turn = true;
            }
            if saw_turn && b.phase == Phase::Walking && b.facing_left {
                approached_bowl = true;
                if b.walk_stage == WalkStage::Stopping {
                    assert!(!stage.petting.engaged);
                }
            }
            if approached_bowl && (b.x - station_x).abs() < 0.1 && b.speed == 0.0 {
                landed = true;
            }
            if let Some((clip, index)) = stage.current_clip_tag() {
                if clip == label && (2..=5).contains(&index) {
                    assert!(landed, "{label}: 尚未停稳便低头");
                    assert!(!stage.petting.engaged, "{label}: 低头时触发了顺毛");
                    head_down = true;
                }
            }
            if head_down && b.phase == Phase::Rest && stage.petting.engaged {
                break;
            }
        }
        assert!(saw_turn && approached_bowl && landed && head_down, "{label}: 未覆盖完整动作");
        assert!(stage.petting.engaged && stage.hand_visible, "{label}: 安静下来后顺毛未恢复");
    }
}
