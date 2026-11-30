//! 桌宠核心共享类型（资产路径解析、活动状态、端坐点播动作、贴边位置、性格画像）。
//!
//! 抽离至 `pawkit-core` 以便独立的 `pawkit-pet` 引擎与宿主共享，彻底消除双向依赖。

use crate::fs_util::config_dir;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PetProfile {
    pub name: String,
    pub breed: String,
    pub birthday: String,
    pub home_date: String,
    pub weight_kg: f32,
    pub personality: Personality,
}

impl Default for PetProfile {
    fn default() -> Self {
        Self {
            name: "进宝".to_string(),
            breed: "海豹手套重点色布偶".to_string(),
            birthday: "2024-05-20".to_string(),
            home_date: "2024-08-15".to_string(),
            weight_kg: 5.8,
            personality: Personality::Gentle,
        }
    }
}

impl PetProfile {
    /// 计算已陪伴主人的天数（若解析失败则返回 None）。
    pub fn days_at_home(&self, today: NaiveDate) -> Option<i64> {
        let d = NaiveDate::parse_from_str(self.home_date.trim(), "%Y-%m-%d").ok()?;
        Some((today - d).num_days().max(0) + 1)
    }

    /// 计算可读的年龄摘要（如 `2 岁 5 个月` 或 `8 个月`）。
    pub fn age_summary(&self, today: NaiveDate) -> Option<String> {
        let b = NaiveDate::parse_from_str(self.birthday.trim(), "%Y-%m-%d").ok()?;
        if b > today {
            return None;
        }
        let total_days = (today - b).num_days();
        let months = (total_days / 30).max(0);
        let years = months / 12;
        let rem_months = months % 12;
        if years > 0 && rem_months > 0 {
            Some(format!("{years} 岁 {rem_months} 个月"))
        } else if years > 0 {
            Some(format!("{years} 岁"))
        } else if months > 0 {
            Some(format!("{months} 个月"))
        } else {
            Some(format!("{} 天", total_days.max(1)))
        }
    }
}

/// 解析素材路径：支持安装目录 `assets/` / `resources/`、外部链接指针 `assets_path.txt`、本地及工作区根资源目录。
#[derive(Clone, Debug)]
pub struct AssetPaths {
    pub motion_jb6: Option<PathBuf>,
    pub keys_dir: PathBuf,
    pub actions_dir: Option<PathBuf>,
    pub props_png: PathBuf,
    pub water_bowl_png: Option<PathBuf>,
    pub landmarks_json: Option<PathBuf>,
    pub icon_ico: Option<PathBuf>,
    pub office_json: Option<PathBuf>,
}

fn find_first_in_roots(roots: &[PathBuf], candidates: &[&str]) -> Option<PathBuf> {
    roots.iter().find_map(|root| {
        candidates
            .iter()
            .map(|rel| root.join(rel))
            .find(|p| p.is_file())
    })
}

impl AssetPaths {
    pub fn discover() -> Result<Self, String> {
        let mut roots: Vec<PathBuf> = Vec::new();
        for key in ["PEEKO_ASSETS_DIR", "JINBAO_ASSETS_DIR"] {
            if let Some(env_dir) = std::env::var_os(key) {
                roots.push(PathBuf::from(env_dir));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                roots.push(exe_dir.join("assets"));
                roots.push(exe_dir.join("resources"));
                if let Ok(ptr) = std::fs::read_to_string(exe_dir.join("assets_path.txt")) {
                    let trimmed = ptr.trim();
                    if !trimmed.is_empty() {
                        roots.push(PathBuf::from(trimmed));
                    }
                }
                // target/release/pawkit.exe 或 target/x86_64.../release/pawkit.exe 向上回溯
                let mut cur = Some(exe_dir);
                for _ in 0..5 {
                    if let Some(d) = cur {
                        roots.push(d.join("resources"));
                        roots.push(d.join("assets"));
                        cur = d.parent();
                    }
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            for ancestor in cwd.ancestors().take(4) {
                roots.push(ancestor.join("resources"));
                roots.push(ancestor.join("assets"));
            }
        }
        #[cfg(any(debug_assertions, test))]
        {
            let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            roots.push(manifest_dir.join("resources"));
            roots.push(manifest_dir.join("assets"));
            if let Some(ws_root) = manifest_dir.parent().and_then(|p| p.parent()) {
                roots.push(ws_root.join("resources"));
                roots.push(ws_root.join("assets"));
            }
        }

        let find_file = |rel: &str| -> Option<PathBuf> {
            roots.iter().map(|r| r.join(rel)).find(|p| p.is_file())
        };
        let find_dir = |rel: &str| -> Option<PathBuf> {
            roots.iter().map(|r| r.join(rel)).find(|p| p.is_dir())
        };

        let motion_jb6 = find_file("motion.jb6");
        let keys_dir = find_dir("keys")
            .ok_or_else(|| "未找到默认宠物关键画格目录 assets/keys，请确认小兜安装目录完整".to_string())?;
        let actions_dir = find_dir("actions").or_else(|| {
            let user_actions = config_dir().join("actions");
            user_actions.is_dir().then_some(user_actions)
        });
        let props_png = find_first_in_roots(&roots, &["props.webp", "props.png"])
            .ok_or_else(|| "未找到场景道具图 assets/props.webp / assets/props.png".to_string())?;
        let water_bowl_png = find_first_in_roots(&roots, &["water_bowl.webp", "water_bowl.png"]);
        let landmarks_json = find_file("landmarks.json");
        let icon_ico = find_file("pawkit.ico")
            .or_else(|| find_file("peeko.ico"))
            .or_else(|| find_file("jinbao.ico"));

        Ok(Self {
            motion_jb6,
            keys_dir,
            actions_dir,
            props_png,
            water_bowl_png,
            landmarks_json,
            icon_ico,
            office_json: None,
        })
    }
}

/// 进宝的九种日常活动（涵盖睡窝、吃饭、玩球、打滚、趴卧、地上睡、正面端坐、散步与去喝水）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Activity {
    BedSleep = 0,
    Eat = 1,
    Play = 2,
    Roll = 3,
    Crouch = 4,
    GroundSleep = 5,
    FrontSit = 6,
    Stroll = 7,
    Drink = 8,
}

impl Activity {
    pub const ALL: [Activity; 9] = [
        Activity::BedSleep,
        Activity::Eat,
        Activity::Play,
        Activity::Roll,
        Activity::Crouch,
        Activity::GroundSleep,
        Activity::FrontSit,
        Activity::Stroll,
        Activity::Drink,
    ];

    pub fn short_label(self) -> &'static str {
        match self {
            Activity::BedSleep => "回窝睡",
            Activity::Eat => "去吃饭",
            Activity::Play => "玩毛线球",
            Activity::Roll => "打个滚",
            Activity::Crouch => "趴着陪我",
            Activity::GroundSleep => "地上睡",
            Activity::FrontSit => "正面端坐",
            Activity::Stroll => "慢慢散步",
            Activity::Drink => "去喝水",
        }
    }

    pub fn rest_clip(self) -> &'static str {
        match self {
            Activity::Eat => "eat",
            Activity::Play => "play",
            Activity::Roll => "roll",
            Activity::Crouch => "crouch",
            Activity::FrontSit | Activity::Stroll | Activity::Drink => "frontsit",
            Activity::BedSleep | Activity::GroundSleep => "sleep",
        }
    }
}

/// 完整连贯动作与过渡桥接动图（源自 `01_完整动作预览` / `02_单段与早期版本`）：
/// - `wake-to-sit`: 睡姿睁眼抬头起身到正面端坐（`08-wake-to-sit-preview`）
/// - `sit-to-sleep`: 正面端坐俯身蜷缩入睡（`13-sit-to-sleep-preview`）
/// - `sit-to-stand`: 正面端坐起立为侧面站姿（`02-sit-to-stand-transparent-preview`）
/// - `stand-to-walk`: 站姿起步行走衔接（`03-stand-to-walk-transparent-preview`）
/// - `stop-to-sit`: 停步顺滑坐回正面端坐（`05-stop-to-sit-transparent-preview`）
/// - `turn-right-to-left`: 朝右站姿原地 180° 转身至朝左（`17-turn-right-to-left-preview`）
/// - `turn-left-to-right`: 朝左站姿原地 180° 转身至朝右（`19-turn-left-to-right-preview`）
pub const BRIDGE_CLIPS: [&str; 7] = [
    "wake-to-sit",
    "sit-to-sleep",
    "sit-to-stand",
    "stand-to-walk",
    "stop-to-sit",
    "turn-right-to-left",
    "turn-left-to-right",
];

pub const OPTIONAL_BRIDGE_CLIPS: [&str; 7] = BRIDGE_CLIPS;

/// 端坐可点播单次原动图动作：
/// - `PetHead`: `09-petted-head.gif` 加上端坐预备和归位画格
/// - `Blink`: `16-sit-blink-preview.png`（5f `[350, 120, 150, 120, 700]` = 1.44s）
/// - `HeadTilt`: `21-sit-head-tilt-preview.png`（8f `[250, 190, 190, 240, 550, 240, 190, 350]` = 2.20s）
/// - `RaisePaw`: `22-sit-raise-paw-preview.png`（8f `[250, 190, 190, 240, 550, 240, 190, 350]` = 2.20s）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SittingAction {
    PetHead,  // 眯眼蹭蹭（摸头撒娇、温柔回应）
    Blink,    // 慢眨眼（温柔对视慢眨蓝眼睛）
    HeadTilt, // 歪头看看（轻提醒与好奇倾听）
    RaisePaw, // 抬爪打招呼（端坐挥爪互动）
}

impl SittingAction {
    pub const ALL: [SittingAction; 4] = [
        SittingAction::PetHead,
        SittingAction::Blink,
        SittingAction::HeadTilt,
        SittingAction::RaisePaw,
    ];

    /// 小窝抽屉与托盘菜单中供用户一键点播的端坐特色动作。
    pub const INTERACTIVE_MENU: [SittingAction; 4] = [
        SittingAction::PetHead,
        SittingAction::Blink,
        SittingAction::HeadTilt,
        SittingAction::RaisePaw,
    ];

    pub fn clip_name(self) -> &'static str {
        match self {
            SittingAction::PetHead => "pet-head",
            SittingAction::Blink => "blink",
            SittingAction::HeadTilt => "head-tilt",
            SittingAction::RaisePaw => "raise-paw",
        }
    }

    pub fn from_clip_name(name: &str) -> Option<Self> {
        let base = name.strip_suffix("-left").unwrap_or(name);
        match base {
            "pet-head" => Some(SittingAction::PetHead),
            "blink" => Some(SittingAction::Blink),
            "head-tilt" => Some(SittingAction::HeadTilt),
            "raise-paw" => Some(SittingAction::RaisePaw),
            _ => None,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            SittingAction::PetHead => "眯眼蹭蹭",
            SittingAction::Blink => "慢眨眼",
            SittingAction::HeadTilt => "歪头看看",
            SittingAction::RaisePaw => "抬爪打招呼",
        }
    }

    pub fn caption(self) -> &'static str {
        match self {
            SittingAction::PetHead => "蹭蹭你的手",
            SittingAction::Blink => "慢慢眨个眼",
            SittingAction::HeadTilt => "歪头看看",
            SittingAction::RaisePaw => "抬爪打招呼",
        }
    }

    /// 单次动作的总时长（秒），包括两端的预备和归位画格。
    #[inline]
    pub fn natural_clip_secs(self) -> f64 {
        self.frame_durations_ms().iter().sum::<u32>() as f64 / 1_000.0
    }

    /// 原生动图各帧的精确停留毫秒数。
    #[inline]
    pub fn frame_durations_ms(self) -> &'static [u32] {
        match self {
            SittingAction::PetHead => &[90, 180, 350, 350, 350, 350, 350, 350, 350, 350, 180, 120],
            SittingAction::Blink => &[350, 120, 150, 120, 700],
            SittingAction::HeadTilt | SittingAction::RaisePaw => {
                &[250, 190, 190, 240, 550, 240, 190, 350]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EdgeDock {
    Left,
    Right,
    Bottom,
}

impl Default for EdgeDock {
    fn default() -> Self {
        Self::Right
    }
}

impl EdgeDock {
    pub const ALL: [EdgeDock; 3] = [EdgeDock::Left, EdgeDock::Right, EdgeDock::Bottom];

    pub fn label(self) -> &'static str {
        match self {
            EdgeDock::Left => "屏幕左边缘",
            EdgeDock::Right => "屏幕右边缘",
            EdgeDock::Bottom => "任务栏底边",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Personality {
    Gentle,  // 温柔乖巧（默认进宝）
    Clingy,  // 粘人跟班
    Aloof,   // 高冷主子
    Playful, // 元气贪玩
}

impl Personality {
    pub const ALL: [Personality; 4] = [
        Personality::Gentle,
        Personality::Clingy,
        Personality::Aloof,
        Personality::Playful,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Personality::Gentle => "温柔乖巧",
            Personality::Clingy => "粘人小跟班",
            Personality::Aloof => "高冷傲娇主子",
            Personality::Playful => "元气贪吃鬼",
        }
    }

    pub fn trait_summary(self) -> &'static str {
        match self {
            Personality::Gentle => "安静端坐与轻柔打盹居多，动作舒缓不抢眼",
            Personality::Clingy => "更爱朝向主人蹭蹭摇尾，互动回应更积极",
            Personality::Aloof => "偏爱趴卧与独立小憩，偶尔慢眨眼巡视工位",
            Personality::Playful => "散步拨球与翻肚皮更活跃，活力满满陪加班",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn find_first_in_roots_prefers_webp_with_png_fallback() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "pawkit-core-asset-roots-{}-{nanos}",
            std::process::id()
        ));
        let primary = base.join("primary");
        let fallback = base.join("fallback");
        std::fs::create_dir_all(&primary).expect("create primary dir");
        std::fs::create_dir_all(&fallback).expect("create fallback dir");

        // Fallback root only has props.png -> resolves props.png
        std::fs::write(fallback.join("props.png"), b"png").expect("write fallback props.png");
        let roots = vec![primary.clone(), fallback.clone()];
        assert_eq!(
            find_first_in_roots(&roots, &["props.webp", "props.png"]),
            Some(fallback.join("props.png"))
        );

        // Same root has both props.png and props.webp -> prefers props.webp
        std::fs::write(fallback.join("props.webp"), b"webp").expect("write fallback props.webp");
        assert_eq!(
            find_first_in_roots(&roots, &["props.webp", "props.png"]),
            Some(fallback.join("props.webp"))
        );

        // Higher-priority root has legacy props.png -> respects root precedence
        std::fs::write(primary.join("props.png"), b"png").expect("write primary props.png");
        assert_eq!(
            find_first_in_roots(&roots, &["props.webp", "props.png"]),
            Some(primary.join("props.png"))
        );

        // water_bowl resolves webp first, then png
        std::fs::write(primary.join("water_bowl.png"), b"png").expect("write water_bowl.png");
        assert_eq!(
            find_first_in_roots(&roots, &["water_bowl.webp", "water_bowl.png"]),
            Some(primary.join("water_bowl.png"))
        );
        std::fs::write(primary.join("water_bowl.webp"), b"webp").expect("write water_bowl.webp");
        assert_eq!(
            find_first_in_roots(&roots, &["water_bowl.webp", "water_bowl.png"]),
            Some(primary.join("water_bowl.webp"))
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
