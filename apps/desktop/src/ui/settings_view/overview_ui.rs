//! 设置 v4（零二级页）：概览状态仪表盘与快调、全分类一页平铺（纯行 + 原地展开行 + 表单弹窗）、分类状态卡与实时摘要。

mod home;
mod level1_rows;
mod summaries;

pub(super) use home::SettingsAlert;
#[allow(unused_imports)]
pub(super) use summaries::{apply_paw_anchor_mode, apply_pet_mode_index, pet_mode_index};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use summaries::live_topic_summary;
