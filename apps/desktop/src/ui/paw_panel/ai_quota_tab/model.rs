//! AI 额度主窗口选择、多池切换选项、时间文案格式化与右侧明细数据模型。

use super::super::*;
use crate::assist::ai_quota::{
    format_compact_tokens, format_money, AiAccount, AiAccountSnapshot, AiAccountStatus,
    AiDisplayMode, AiQuotaWindow,
};
use crate::ui::i18n::{l_loc, AppLocale};
use chrono::{Datelike, TimeZone, Weekday};

/// 选取主视图展示的核心配额窗口（保证左环百分比、左标题与重置时间 100% 同源）：
/// 1. 若存在已用尽窗口（`remaining_pct <= 0.05`），优先提示最短周期的耗尽窗口；
/// 2. 否则选取周期最长的核心配额窗口（例如 7 天优先于 5 小时），并列时取首项。
pub(crate) fn select_primary_window(windows: &[AiQuotaWindow]) -> Option<&AiQuotaWindow> {
    if windows.is_empty() {
        return None;
    }
    if let Some(dep) = windows
        .iter()
        .filter(|w| w.remaining_pct <= 0.05)
        .min_by_key(|w| w.window_secs.unwrap_or(i64::MAX))
    {
        return Some(dep);
    }
    windows
        .iter()
        .enumerate()
        .max_by(|(idx_a, a), (idx_b, b)| {
            let sa = a.window_secs.unwrap_or(0);
            let sb = b.window_secs.unwrap_or(0);
            sa.cmp(&sb).then_with(|| idx_b.cmp(idx_a))
        })
        .map(|(_, w)| w)
}

/// 解析当前账号在左环展示的目标窗口：
/// 若用户主动点选了某窗口（如切换至 `Gemini 本周`）且该窗口仍在快照中，则优先展示该窗口；
/// 否则回落到默认主窗口选取逻辑 [`select_primary_window`]。
pub(crate) fn resolve_active_primary_window<'a>(
    windows: &'a [AiQuotaWindow],
    selected_label: Option<&str>,
) -> Option<&'a AiQuotaWindow> {
    if let Some(sel) = selected_label {
        if let Some(found) = windows.iter().find(|w| w.label == sel) {
            return Some(found);
        }
    }
    select_primary_window(windows)
}

/// 从复合窗口标签（如 `"Claude/GPT 本周"` / `"Gemini 本周"`）提取紧凑的模型池切换短名。
fn short_pool_chip_label(label: &str) -> String {
    let trimmed = label.trim();
    for suffix in [
        " 本周",
        "本周",
        " 周额度",
        "周额度",
        " 7天",
        " 7 天",
        "7天",
        " 本月",
        "本月",
        " Weekly",
        " Wk",
        " 7d",
        " Monthly",
    ] {
        if let Some(prefix) = trimmed.strip_suffix(suffix) {
            let p = prefix.trim().trim_end_matches('·').trim();
            if !p.is_empty() {
                return p.to_string();
            }
        }
    }
    trimmed.to_string()
}

/// 提取左栏可切换的同周期核心额度池（例如 Antigravity 的 `Claude/GPT 本周` 与 `Gemini 本周`）：
/// - 仅在存在 `>= 2` 个共享最长周期（如周额度）的窗口时返回稳定排序后的选项列表；
/// - 顺序按短名不区分大小写稳定排序，避免额度波动时切换按钮左右跳动。
pub(super) fn collect_weekly_switch_options(windows: &[AiQuotaWindow]) -> Vec<(&AiQuotaWindow, String)> {
    let Some(max_secs) = windows.iter().filter_map(|w| w.window_secs).max() else {
        return Vec::new();
    };
    let mut opts: Vec<(&AiQuotaWindow, String)> = windows
        .iter()
        .filter(|w| w.window_secs == Some(max_secs))
        .map(|w| (w, short_pool_chip_label(&w.label)))
        .collect();
    if opts.len() < 2 {
        return Vec::new();
    }
    opts.sort_by(|a, b| {
        a.1.to_ascii_lowercase()
            .cmp(&b.1.to_ascii_lowercase())
            .then_with(|| a.0.label.cmp(&b.0.label))
    });
    opts
}

fn localize_window_label_en(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return "Quota".to_string();
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    match compact.as_str() {
        "7天" | "周额度" | "本周" | "7天额度" => return "7-Day".to_string(),
        "5小时" | "5小时额度" => return "5-Hour".to_string(),
        "24小时" | "1天" | "今日" | "24小时额度" => return "24-Hour".to_string(),
        "30天" | "月额度" | "本月" | "30天额度" => return "30-Day".to_string(),
        _ => {}
    }
    for (suffix, en_suffix) in [
        (" 本周", " Wk"),
        ("本周", " Wk"),
        (" 周额度", " Wk"),
        ("周额度", " Wk"),
        (" 本月", " Mo"),
        ("本月", " Mo"),
        (" 月额度", " Mo"),
        ("月额度", " Mo"),
        (" 今日", " Today"),
        ("今日", " Today"),
        (" 5 小时", " 5h"),
        (" 5小时", " 5h"),
        ("5小时", " 5h"),
        (" 24 小时", " 24h"),
        (" 24小时", " 24h"),
        ("24小时", " 24h"),
        (" 7 天", " 7d"),
        (" 7天", " 7d"),
        ("7天", " 7d"),
        (" 30 天", " 30d"),
        (" 30天", " 30d"),
        ("30天", " 30d"),
        ("额度", ""),
        ("配额", ""),
    ] {
        if let Some(prefix) = trimmed.strip_suffix(suffix) {
            let p = prefix.trim().trim_end_matches('·').trim();
            if !p.is_empty() {
                return format!("{p}{en_suffix}");
            }
        }
    }
    trimmed.to_string()
}

/// 将短窗口标签规范化为清晰可读的主标题（如 `"7天"` -> `"7 天额度"`，`"5小时"` -> `"5 小时额度"`；
/// 已包含模型池与周期的复合标签如 `"Claude/GPT 本周"` / `"Gemini 5 小时"` 直接保留原义避免冗余截断）。
pub(crate) fn format_primary_window_title(win: &AiQuotaWindow) -> String {
    format_primary_window_title_for(win, AppLocale::ZhCn)
}

#[allow(dead_code)]
pub(crate) fn format_primary_window_title_for(win: &AiQuotaWindow, locale: AppLocale) -> String {
    let trimmed = win.label.trim();
    if trimmed.is_empty() {
        return l_loc(locale, "当前额度", "Current Quota").to_string();
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if locale.is_english() {
        return match compact.as_str() {
            "7天" | "周额度" | "本周" | "7天额度" => "7-Day Quota".to_string(),
            "5小时" | "5小时额度" => "5-Hour Quota".to_string(),
            "24小时" | "1天" | "今日" | "24小时额度" => "24-Hour Quota".to_string(),
            "30天" | "月额度" | "本月" | "30天额度" => "30-Day Quota".to_string(),
            _ => localize_window_label_en(trimmed),
        };
    }
    match compact.as_str() {
        "7天" | "周额度" | "本周" | "7天额度" => "7 天额度".to_string(),
        "5小时" | "5小时额度" => "5 小时额度".to_string(),
        "24小时" | "1天" | "今日" | "24小时额度" => "24 小时额度".to_string(),
        "30天" | "月额度" | "本月" | "30天额度" => "30 天额度".to_string(),
        _ => {
            let has_pool_and_cadence = (trimmed.contains(' ') || trimmed.contains('·'))
                && (trimmed.ends_with("本周")
                    || trimmed.ends_with("本月")
                    || trimmed.ends_with("今日")
                    || trimmed.ends_with("小时")
                    || trimmed.ends_with("天"));
            if trimmed.ends_with("额度")
                || trimmed.ends_with("配额")
                || trimmed.ends_with("用量")
                || trimmed.ends_with("点数")
                || has_pool_and_cadence
            {
                trimmed.to_string()
            } else {
                format!("{trimmed}额度")
            }
        }
    }
}

/// 格式化重置时间（如 `周三 03:41 重置`；同一自然日则显示 `今日 HH:MM 重置`；无时间戳时返回空串）。
pub(crate) fn format_reset_schedule(reset_at_ts: Option<i64>, now_ts: i64) -> String {
    format_reset_schedule_for(reset_at_ts, now_ts, AppLocale::ZhCn)
}

#[allow(dead_code)]
pub(crate) fn format_reset_schedule_for(
    reset_at_ts: Option<i64>,
    now_ts: i64,
    locale: AppLocale,
) -> String {
    let Some(reset_ts) = reset_at_ts else {
        return String::new();
    };
    let Some(reset_dt) = Local.timestamp_opt(reset_ts, 0).single() else {
        return String::new();
    };
    let hm = reset_dt.format("%H:%M");
    if let Some(now_dt) = Local.timestamp_opt(now_ts, 0).single() {
        if reset_dt.date_naive() == now_dt.date_naive() {
            return if locale.is_english() {
                format!("Resets today {hm}")
            } else {
                format!("今日 {hm} 重置")
            };
        }
    }
    if locale.is_english() {
        let wd = match reset_dt.weekday() {
            Weekday::Mon => "Mon",
            Weekday::Tue => "Tue",
            Weekday::Wed => "Wed",
            Weekday::Thu => "Thu",
            Weekday::Fri => "Fri",
            Weekday::Sat => "Sat",
            Weekday::Sun => "Sun",
        };
        return format!("Resets {wd} {hm}");
    }
    let wd = match reset_dt.weekday() {
        Weekday::Mon => "周一",
        Weekday::Tue => "周二",
        Weekday::Wed => "周三",
        Weekday::Thu => "周四",
        Weekday::Fri => "周五",
        Weekday::Sat => "周六",
        Weekday::Sun => "周日",
    };
    format!("{wd} {hm} 重置")
}

/// 生成顶栏右侧更新时间标签与是否缓存态标记。
pub(crate) fn format_strip_status_text(
    status: Option<&AiAccountStatus>,
    refreshing: bool,
    recent_hint: bool,
) -> (String, bool) {
    format_strip_status_text_for(status, refreshing, recent_hint, AppLocale::ZhCn)
}

#[allow(dead_code)]
pub(crate) fn format_strip_status_text_for(
    status: Option<&AiAccountStatus>,
    refreshing: bool,
    recent_hint: bool,
    locale: AppLocale,
) -> (String, bool) {
    if refreshing {
        return (l_loc(locale, "同步中…", "Syncing…").to_string(), false);
    }
    match status {
        Some(AiAccountStatus::Stale { snapshot, .. }) => {
            let hm = (snapshot.updated_at_ts > 0)
                .then(|| {
                    Local
                        .timestamp_opt(snapshot.updated_at_ts, 0)
                        .single()
                        .map(|dt| dt.format("%H:%M").to_string())
                })
                .flatten();
            match hm {
                Some(t) => (
                    if locale.is_english() {
                        format!("Cached {t}")
                    } else {
                        format!("缓存 {t}")
                    },
                    true,
                ),
                None => (l_loc(locale, "缓存记录", "Cached").to_string(), true),
            }
        }
        Some(AiAccountStatus::Live(snap)) => {
            let hm = (snap.updated_at_ts > 0)
                .then(|| {
                    Local
                        .timestamp_opt(snap.updated_at_ts, 0)
                        .single()
                        .map(|dt| dt.format("%H:%M").to_string())
                })
                .flatten();
            match hm {
                Some(t) => (
                    if locale.is_english() {
                        format!("Upd {t}")
                    } else {
                        format!("{t} 更新")
                    },
                    false,
                ),
                None => (l_loc(locale, "已同步", "Synced").to_string(), false),
            }
        }
        Some(AiAccountStatus::Error(_)) => {
            (l_loc(locale, "同步异常", "Sync err").to_string(), false)
        }
        Some(AiAccountStatus::Loading) | None => {
            if recent_hint {
                (l_loc(locale, "已同步", "Synced").to_string(), false)
            } else {
                (l_loc(locale, "同步中…", "Syncing…").to_string(), false)
            }
        }
    }
}

pub(super) struct DetailMetricRow {
    pub(super) label: String,
    pub(super) value: String,
    pub(super) alert_used_pct: Option<f32>,
    /// 若该行对应一个可聚焦至左环查看的配额窗口，记录其原始 `AiQuotaWindow.label`。
    pub(super) select_window_label: Option<String>,
}

pub(super) struct RightDetailModel {
    pub(super) title: &'static str,
    pub(super) rows: Vec<DetailMetricRow>,
}

#[cfg(test)]
pub(super) fn build_right_detail_model(
    acc: &AiAccount,
    snap: &AiAccountSnapshot,
    mode: AiDisplayMode,
) -> RightDetailModel {
    build_right_detail_model_with_primary(acc, snap, mode, select_primary_window(&snap.windows))
}

pub(super) fn build_right_detail_model_with_primary(
    acc: &AiAccount,
    snap: &AiAccountSnapshot,
    mode: AiDisplayMode,
    primary_win: Option<&AiQuotaWindow>,
) -> RightDetailModel {
    build_right_detail_model_with_primary_for(acc, snap, mode, primary_win, AppLocale::ZhCn)
}

#[allow(dead_code)]
pub(super) fn build_right_detail_model_with_primary_for(
    acc: &AiAccount,
    snap: &AiAccountSnapshot,
    mode: AiDisplayMode,
    primary_win: Option<&AiQuotaWindow>,
    locale: AppLocale,
) -> RightDetailModel {
    // Case A: 本机 Token（优先对齐图 1，并按需附加公开单价 USD 估算与主力模型分解）
    if let Some(tok) = &snap.local_tokens {
        let today_val = if tok.today_cost_usd >= 0.01 {
            format!(
                "{} · {}",
                format_compact_tokens(tok.today_tokens),
                format_money("$", tok.today_cost_usd)
            )
        } else {
            format_compact_tokens(tok.today_tokens)
        };
        let week_val = if tok.week_cost_usd >= 0.01 {
            format!(
                "{} · {}",
                format_compact_tokens(tok.week_tokens),
                format_money("$", tok.week_cost_usd)
            )
        } else {
            format_compact_tokens(tok.week_tokens)
        };
        let mut rows = vec![
            DetailMetricRow {
                label: l_loc(locale, "今日", "Today").to_string(),
                value: today_val,
                alert_used_pct: None,
                select_window_label: None,
            },
            DetailMetricRow {
                label: l_loc(locale, "近 7 天", "Last 7d").to_string(),
                value: week_val,
                alert_used_pct: None,
                select_window_label: None,
            },
        ];
        if let Some(top_m) = tok.by_model.first() {
            let short_lbl: String = top_m.model.chars().take(14).collect();
            let val = if top_m.week_cost_usd >= 0.01 {
                format!(
                    "{} · {}",
                    format_compact_tokens(top_m.week_tokens),
                    format_money("$", top_m.week_cost_usd)
                )
            } else {
                format_compact_tokens(top_m.week_tokens)
            };
            rows.push(DetailMetricRow {
                label: short_lbl,
                value: val,
                alert_used_pct: None,
                select_window_label: None,
            });
        }
        return RightDetailModel {
            title: l_loc(locale, "本机 Token", "Local Tokens"),
            rows,
        };
    }

    // Case B: 多窗口明细
    if snap.windows.len() >= 2 {
        let windows_for_rows: Vec<&AiQuotaWindow> = if snap.windows.len() >= 3 {
            // 3 个及以上窗口（如 Antigravity 的 Claude/GPT + Gemini 周/5h 4 窗口）：
            // 左环已突出展示当前聚焦窗口，右栏「窗口明细」展示其余全部窗口（最多 4 行），
            // 长周期（本周）优先排前、同周期按剩余比例从低到高排序，确保 Gemini 本周等关键额度池完整可见。
            let mut others: Vec<&AiQuotaWindow> = snap
                .windows
                .iter()
                .filter(|w| primary_win.is_none_or(|p| !std::ptr::eq(*w, p)))
                .collect();
            others.sort_by(|a, b| {
                b.window_secs
                    .unwrap_or(0)
                    .cmp(&a.window_secs.unwrap_or(0))
                    .then_with(|| a.remaining_pct.total_cmp(&b.remaining_pct))
            });
            others.truncate(4);
            others
        } else {
            let mut sorted: Vec<&AiQuotaWindow> = snap.windows.iter().collect();
            sorted.sort_by_key(|w| w.window_secs.unwrap_or(i64::MAX));
            sorted
        };
        let rows = windows_for_rows
            .into_iter()
            .map(|win| {
                let used = win.used_pct();
                let val = if let Some((rem, lim, unit)) = &win.count_detail {
                    match mode {
                        AiDisplayMode::Remaining => format!("{:.0}/{:.0}{unit}", rem, lim),
                        AiDisplayMode::Used => {
                            format!("{:.0}/{:.0}{unit}", (lim - rem).max(0.0), lim)
                        }
                    }
                } else {
                    format!("{:.0}%", win.display_pct(mode).round())
                };
                let display_label = if locale.is_english() {
                    localize_window_label_en(&win.label)
                } else {
                    win.label.clone()
                };
                DetailMetricRow {
                    label: display_label,
                    value: val,
                    alert_used_pct: (win.remaining_pct <= 0.05 || used >= 70.0).then_some(used),
                    select_window_label: Some(win.label.clone()),
                }
            })
            .collect();
        return RightDetailModel {
            title: l_loc(locale, "窗口明细", "Windows"),
            rows,
        };
    }

    // Case C: 钱包 / API 余额
    if let Some(wallet) = &snap.wallet {
        let depleted = !wallet.unlimited && wallet.remaining <= 0.0;
        let bal_val = if wallet.unlimited {
            l_loc(locale, "无限", "Unlimited").to_string()
        } else {
            format_money(&wallet.currency_symbol, wallet.remaining)
        };
        let mut rows = vec![DetailMetricRow {
            label: l_loc(locale, "当前余额", "Balance").to_string(),
            value: bal_val,
            alert_used_pct: depleted.then_some(100.0),
            select_window_label: None,
        }];
        if let Some(d) = wallet.today_spend {
            rows.push(DetailMetricRow {
                label: l_loc(locale, "今日消耗", "Today").to_string(),
                value: format_money(&wallet.currency_symbol, d),
                alert_used_pct: None,
                select_window_label: None,
            });
        } else if let Some(m) = wallet.month_spend {
            rows.push(DetailMetricRow {
                label: l_loc(locale, "本月消耗", "Month").to_string(),
                value: format_money(&wallet.currency_symbol, m),
                alert_used_pct: None,
                select_window_label: None,
            });
        } else if let Some(g) = wallet.granted {
            rows.push(DetailMetricRow {
                label: l_loc(locale, "赠金", "Bonus").to_string(),
                value: format_money(&wallet.currency_symbol, g),
                alert_used_pct: None,
                select_window_label: None,
            });
        } else if let Some(t) = wallet.topped_up {
            rows.push(DetailMetricRow {
                label: if t < 0.0 {
                    l_loc(locale, "现金", "Cash")
                } else {
                    l_loc(locale, "充值", "Top-up")
                }
                .to_string(),
                value: format_money(&wallet.currency_symbol, t),
                alert_used_pct: None,
                select_window_label: None,
            });
        } else {
            rows.push(DetailMetricRow {
                label: l_loc(locale, "满额基准", "Target").to_string(),
                value: format_money(&wallet.currency_symbol, acc.target_balance),
                alert_used_pct: None,
                select_window_label: None,
            });
        }
        return RightDetailModel {
            title: l_loc(locale, "账户余额", "Balance"),
            rows,
        };
    }

    // Case D: 单窗口配额详情
    if let Some(win) = snap.windows.first() {
        let row1 = match mode {
            AiDisplayMode::Remaining => DetailMetricRow {
                label: l_loc(locale, "已用占比", "Used").to_string(),
                value: format!("{:.0}%", win.used_pct().round()),
                alert_used_pct: (win.used_pct() >= 70.0).then_some(win.used_pct()),
                select_window_label: None,
            },
            AiDisplayMode::Used => DetailMetricRow {
                label: l_loc(locale, "可用占比", "Left").to_string(),
                value: format!("{:.0}%", win.remaining_pct.clamp(0.0, 100.0).round()),
                alert_used_pct: (win.remaining_pct <= 30.0).then_some(win.used_pct()),
                select_window_label: None,
            },
        };
        let row2 = if let Some((rem, lim, unit)) = &win.count_detail {
            let (lbl, num) = match mode {
                AiDisplayMode::Remaining => (l_loc(locale, "剩余次数", "Left"), *rem),
                AiDisplayMode::Used => (l_loc(locale, "已用次数", "Used"), (lim - rem).max(0.0)),
            };
            DetailMetricRow {
                label: lbl.to_string(),
                value: format!("{:.0}/{:.0}{unit}", num, lim),
                alert_used_pct: None,
                select_window_label: None,
            }
        } else {
            DetailMetricRow {
                label: l_loc(locale, "当前方案", "Plan").to_string(),
                value: if snap.plan.trim().is_empty() {
                    l_loc(locale, "实时同步", "Live").to_string()
                } else {
                    snap.plan.trim().to_string()
                },
                alert_used_pct: None,
                select_window_label: None,
            }
        };
        return RightDetailModel {
            title: l_loc(locale, "配额详情", "Details"),
            rows: vec![row1, row2],
        };
    }

    RightDetailModel {
        title: l_loc(locale, "配额详情", "Details"),
        rows: vec![
            DetailMetricRow {
                label: l_loc(locale, "状态", "Status").to_string(),
                value: l_loc(locale, "已同步", "Synced").to_string(),
                alert_used_pct: None,
                select_window_label: None,
            },
            DetailMetricRow {
                label: l_loc(locale, "方案", "Plan").to_string(),
                value: if snap.plan.trim().is_empty() {
                    l_loc(locale, "实时同步", "Live").to_string()
                } else {
                    snap.plan.trim().to_string()
                },
                alert_used_pct: None,
                select_window_label: None,
            },
        ],
    }
}

/// 统一计算大进度环的弧度占比、语义已用比、中心主数值、副标签与耗尽态。
#[cfg(test)]
pub(super) fn hero_ring_metrics(
    snap: &AiAccountSnapshot,
    acc: &AiAccount,
    mode: AiDisplayMode,
) -> (f32, f32, String, String, bool) {
    hero_ring_metrics_for_window(select_primary_window(&snap.windows), snap, acc, mode)
}

pub(super) fn hero_ring_metrics_for_window(
    primary_win: Option<&AiQuotaWindow>,
    snap: &AiAccountSnapshot,
    acc: &AiAccount,
    mode: AiDisplayMode,
) -> (f32, f32, String, String, bool) {
    hero_ring_metrics_for_window_for(primary_win, snap, acc, mode, AppLocale::ZhCn)
}

#[allow(dead_code)]
pub(super) fn hero_ring_metrics_for_window_for(
    primary_win: Option<&AiQuotaWindow>,
    snap: &AiAccountSnapshot,
    acc: &AiAccount,
    mode: AiDisplayMode,
    locale: AppLocale,
) -> (f32, f32, String, String, bool) {
    let mode_sub = match mode {
        AiDisplayMode::Remaining => l_loc(locale, "可用额度", "Left"),
        AiDisplayMode::Used => l_loc(locale, "已用额度", "Used"),
    };

    if let Some(win) = primary_win {
        let depleted = win.remaining_pct <= 0.05;
        let used = win.used_pct();
        let shown = win.display_pct(mode).clamp(0.0, 100.0);
        let pct_int = shown.round() as i32;
        let sub = if depleted && mode == AiDisplayMode::Remaining {
            l_loc(locale, "已用尽", "Depleted").to_string()
        } else {
            mode_sub.to_string()
        };
        return (shown / 100.0, used, format!("{pct_int}%"), sub, depleted);
    }

    if let Some(w) = &snap.wallet {
        if w.unlimited {
            return (
                1.0,
                0.0,
                "∞".to_string(),
                l_loc(locale, "无限额度", "Unlimited").to_string(),
                false,
            );
        }
        if w.remaining < 0.0 {
            return (
                0.0,
                100.0,
                l_loc(locale, "欠费", "Due").to_string(),
                l_loc(locale, "需充值", "Top up").to_string(),
                true,
            );
        }
        if w.remaining <= 0.0 {
            return (
                0.0,
                100.0,
                "0%".to_string(),
                l_loc(locale, "已耗尽", "Empty").to_string(),
                true,
            );
        }
        let rem_pct =
            ((w.remaining / acc.target_balance.max(1.0)) * 100.0).clamp(0.0, 100.0) as f32;
        let used = (100.0 - rem_pct).clamp(0.0, 100.0);
        let shown = match mode {
            AiDisplayMode::Remaining => rem_pct,
            AiDisplayMode::Used => used,
        };
        return (
            shown / 100.0,
            used,
            format!("{:.0}%", shown.round()),
            mode_sub.to_string(),
            false,
        );
    }

    if let Some(tok) = &snap.local_tokens {
        let frac = if tok.today_tokens > 0 {
            let denom = tok.week_tokens.max(tok.today_tokens).max(1) as f32;
            (tok.today_tokens as f32 / denom).clamp(0.12, 1.0)
        } else {
            0.0
        };
        return (
            frac,
            0.0,
            format_compact_tokens(tok.today_tokens),
            l_loc(locale, "今日用量", "Today").to_string(),
            false,
        );
    }

    (0.0, 0.0, "--".to_string(), mode_sub.to_string(), false)
}
