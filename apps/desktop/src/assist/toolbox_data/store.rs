//! 工具箱原子持久化存储（`%APPDATA%\Pawkit\toolbox.json`），基于 `pawkit_core::fs_util` 崩溃安全写入。

use super::anniversary::{parse_flexible_date, AnniversaryCalc, AnniversaryItem};
use super::muyu::MuyuStore;
use super::notes::{NoteColor, QuickNote};
use super::salary::SalaryConfig;
use super::{gen_toolbox_id, MAX_ANNIVERSARIES, MAX_NOTES, MAX_NOTE_CONTENT_CHARS};
use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolboxStore {
    pub notes: Vec<QuickNote>,
    pub anniversaries: Vec<AnniversaryItem>,
    pub salary: SalaryConfig,
    pub muyu: MuyuStore,
    #[serde(default)]
    pub stopwatch_show_in_capsule: bool,
    #[serde(default)]
    pub anniversary_show_in_capsule: bool,
}

impl ToolboxStore {
    pub fn default_path() -> PathBuf {
        pawkit_core::fs_util::config_dir().join("toolbox.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mut store) => {
                store.sanitize();
                store
            }
            Err(_) => {
                if !bytes.is_empty() {
                    let ts = Local::now().timestamp();
                    let backup = path.with_file_name(format!("toolbox.json.corrupt-{ts}.bak"));
                    let _ = std::fs::write(backup, &bytes);
                }
                Self::default()
            }
        }
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::default_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let mut cleaned = self.clone();
        cleaned.sanitize();
        let data = serde_json::to_vec_pretty(&cleaned).map_err(|e| format!("序列化失败：{e}"))?;
        pawkit_core::fs_util::atomic_write(path, &data)
            .map_err(|e| format!("保存工具箱数据失败：{e}"))
    }

    pub fn sanitize(&mut self) {
        if self.notes.len() > MAX_NOTES {
            self.notes.truncate(MAX_NOTES);
        }
        for n in &mut self.notes {
            if n.id.trim().is_empty() {
                n.id = gen_toolbox_id("note");
            }
            if n.content.chars().count() > MAX_NOTE_CONTENT_CHARS {
                n.content = n.content.chars().take(MAX_NOTE_CONTENT_CHARS).collect();
            }
        }
        if self.anniversaries.len() > MAX_ANNIVERSARIES {
            self.anniversaries.truncate(MAX_ANNIVERSARIES);
        }
        for a in &mut self.anniversaries {
            if a.id.trim().is_empty() {
                a.id = gen_toolbox_id("anniv");
            }
            if let Some(d) = parse_flexible_date(&a.date) {
                a.date = d.format("%Y-%m-%d").to_string();
            }
        }
        self.salary.sanitize();
        self.muyu.sanitize();
    }

    pub fn add_note(&mut self, title: String, content: String, color: NoteColor) -> String {
        let note = QuickNote {
            id: gen_toolbox_id("note"),
            title,
            content,
            color,
            pinned: false,
            updated_at_ts: Local::now().timestamp(),
        };
        let id = note.id.clone();
        self.notes.insert(0, note);
        if self.notes.len() > MAX_NOTES {
            self.notes.truncate(MAX_NOTES);
        }
        id
    }

    pub fn sorted_note_indices(&self) -> Vec<usize> {
        let mut idxs: Vec<usize> = (0..self.notes.len()).collect();
        idxs.sort_by(|&a, &b| {
            self.notes[b]
                .pinned
                .cmp(&self.notes[a].pinned)
                .then_with(|| self.notes[b].updated_at_ts.cmp(&self.notes[a].updated_at_ts))
        });
        idxs
    }

    pub fn add_anniversary(&mut self, mut item: AnniversaryItem) -> Result<String, String> {
        let title = item.title.trim().to_string();
        if title.is_empty() {
            return Err("请输入纪念日名称".into());
        }
        let date = parse_flexible_date(&item.date)
            .ok_or_else(|| "日期格式无效，请输入如 2024-08-15".to_string())?;
        item.title = title;
        item.date = date.format("%Y-%m-%d").to_string();
        if item.id.trim().is_empty() {
            item.id = gen_toolbox_id("anniv");
        }
        let id = item.id.clone();
        if let Some(existing) = self.anniversaries.iter_mut().find(|a| a.id == id) {
            *existing = item;
        } else {
            self.anniversaries.push(item);
            if self.anniversaries.len() > MAX_ANNIVERSARIES {
                self.anniversaries.truncate(MAX_ANNIVERSARIES);
            }
        }
        Ok(id)
    }

    pub fn sorted_anniversary_indices(&self, today: NaiveDate) -> Vec<usize> {
        let mut idxs: Vec<usize> = (0..self.anniversaries.len()).collect();
        idxs.sort_by(|&a, &b| {
            let ia = &self.anniversaries[a];
            let ib = &self.anniversaries[b];
            let ca = ia.compute(today);
            let cb = ib.compute(today);
            let key = |item: &AnniversaryItem, c: Option<AnniversaryCalc>| -> (u8, i64) {
                let pin_rank = if item.pinned { 0 } else { 1 };
                let dist = match c {
                    Some(cc) if cc.is_today => -1,
                    Some(cc) if cc.days_until_next > 0 => cc.days_until_next,
                    Some(cc) => 100_000 + (-cc.days_until_next),
                    None => 999_999,
                };
                (pin_rank, dist)
            };
            key(ia, ca).cmp(&key(ib, cb))
        });
        idxs
    }
}
