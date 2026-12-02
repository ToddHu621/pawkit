//! 便签随手记数据模型（多条便签、色标分类、置顶与一键复制）。

use super::gen_toolbox_id;
use chrono::Local;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteColor {
    #[default]
    Default,
    Amber,
    Sage,
    Sky,
    Rose,
}

impl NoteColor {
    pub const ALL: [Self; 5] = [Self::Default, Self::Amber, Self::Sage, Self::Sky, Self::Rose];

    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Default => [0x94, 0xA3, 0xB8],
            Self::Amber => [0xF5, 0x9E, 0x0B],
            Self::Sage => [0x10, 0xB9, 0x81],
            Self::Sky => [0x38, 0xBD, 0xF8],
            Self::Rose => [0xF4, 0x3F, 0x5E],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "默认",
            Self::Amber => "暖琥",
            Self::Sage => "青竹",
            Self::Sky => "晴空",
            Self::Rose => "绯樱",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickNote {
    pub id: String,
    pub title: String,
    pub content: String,
    pub color: NoteColor,
    pub pinned: bool,
    pub updated_at_ts: i64,
}

impl Default for QuickNote {
    fn default() -> Self {
        Self {
            id: gen_toolbox_id("note"),
            title: String::new(),
            content: String::new(),
            color: NoteColor::Default,
            pinned: false,
            updated_at_ts: Local::now().timestamp(),
        }
    }
}

impl QuickNote {
    /// 列表展示标题：优先取显式标题，否则取正文首个非空行，空便签显示「新便签」。
    pub fn display_title(&self) -> String {
        let t = self.title.trim();
        if !t.is_empty() {
            return t.to_string();
        }
        if let Some(line) = self.content.lines().map(str::trim).find(|l| !l.is_empty()) {
            return line.chars().take(24).collect();
        }
        "新便签".to_string()
    }

    pub fn full_copy_text(&self) -> String {
        let t = self.title.trim();
        let c = self.content.trim();
        if t.is_empty() {
            c.to_string()
        } else if c.is_empty() {
            t.to_string()
        } else {
            format!("{t}\n{c}")
        }
    }
}
