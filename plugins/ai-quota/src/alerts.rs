use super::{AiAccount, AiAccountSnapshot, AiQuotaWindow};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const LOW: u8 = 15;
const CRITICAL: u8 = 3;

// Only the stages already sent are stored. The percentages on screen can still update every poll.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct QuotaAlertHistory {
    windows: HashMap<String, HashMap<String, WindowNotice>>,
    empty_wallets: HashSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct WindowNotice {
    reset_at: Option<i64>,
    threshold: u8,
}

#[derive(Debug, PartialEq)]
pub enum QuotaAlert<'a> {
    Window {
        window: &'a AiQuotaWindow,
        threshold: u8,
    },
    EmptyWallet,
}

impl QuotaAlertHistory {
    pub fn retain_accounts(&mut self, accounts: &[AiAccount]) -> bool {
        let before = self.windows.len() + self.empty_wallets.len();
        self.windows
            .retain(|id, _| accounts.iter().any(|a| a.id == *id));
        self.empty_wallets
            .retain(|id| accounts.iter().any(|a| a.id == *id));
        before != self.windows.len() + self.empty_wallets.len()
    }

    /// Returns whether the saved history changed, and at most one notification for this reading.
    pub fn observe<'a>(
        &mut self,
        id: &str,
        selected: &str,
        snapshot: &'a AiAccountSnapshot,
    ) -> (bool, Option<QuotaAlert<'a>>) {
        if let Some(window) = snapshot.selected_or_critical_window(Some(selected)) {
            let saved = self
                .windows
                .get(id)
                .and_then(|windows| windows.get(&window.label))
                .copied();
            let (next, threshold) = next_window_notice(saved, window, snapshot.updated_at_ts);
            if saved == next {
                return (false, None);
            }
            if let Some(next) = next {
                self.windows
                    .entry(id.to_owned())
                    .or_default()
                    .insert(window.label.clone(), next);
            } else if let Some(windows) = self.windows.get_mut(id) {
                windows.remove(&window.label);
            }
            return (
                true,
                threshold.map(|threshold| QuotaAlert::Window { window, threshold }),
            );
        }

        let Some(wallet) = &snapshot.wallet else {
            return (false, None);
        };
        if !wallet.unlimited && wallet.remaining <= 0.0 && !self.empty_wallets.contains(id) {
            self.empty_wallets.insert(id.to_owned());
            return (true, Some(QuotaAlert::EmptyWallet));
        }
        let recovered = wallet.unlimited || wallet.remaining > 1.0;
        (recovered && self.empty_wallets.remove(id), None)
    }
}

fn next_window_notice(
    mut saved: Option<WindowNotice>,
    window: &AiQuotaWindow,
    reading_at: i64,
) -> (Option<WindowNotice>, Option<u8>) {
    let remaining = window.remaining_pct;
    if !remaining.is_finite() {
        return (saved, None);
    }
    let reset = window.reset_at_ts.filter(|&ts| ts > 0);
    if let Some(prior) = saved {
        // A provider can revise or jitter its estimate before the current window actually expires.
        let renewed = match (prior.reset_at, reset) {
            (Some(old), Some(new)) => reading_at >= old && new.saturating_sub(old) > 600,
            // Without a reset timestamp a substantial balance recovery is our only renewal signal.
            (old, None) => remaining >= f32::from(LOW + 5) && old.is_none_or(|ts| reading_at >= ts),
            _ => false,
        };
        if renewed {
            saved = None;
        } else if prior.reset_at.is_none() && reset.is_some() {
            saved = Some(WindowNotice {
                reset_at: reset,
                ..prior
            });
        }
    }
    let threshold = if remaining <= f32::from(CRITICAL) {
        CRITICAL
    } else if remaining <= f32::from(LOW) {
        LOW
    } else {
        return (saved, None);
    };
    if saved.is_some_and(|notice| notice.threshold <= threshold) {
        return (saved, None);
    }
    let reset_at = saved.and_then(|notice| notice.reset_at).or(reset);
    (
        Some(WindowNotice {
            reset_at,
            threshold,
        }),
        Some(threshold),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(label: &str, pct: f32, reset: Option<i64>) -> AiQuotaWindow {
        AiQuotaWindow {
            label: label.into(),
            remaining_pct: pct,
            reset_at_ts: reset,
            window_secs: None,
            count_detail: None,
        }
    }

    fn scan(history: &mut QuotaAlertHistory, pct: f32, reset: Option<i64>, now: i64) -> Option<u8> {
        let snap = AiAccountSnapshot {
            windows: vec![window("5h", pct, reset)],
            updated_at_ts: now,
            ..Default::default()
        };
        match history.observe("a", "", &snap).1 {
            Some(QuotaAlert::Window { threshold, .. }) => Some(threshold),
            _ => None,
        }
    }

    #[test]
    fn low_quota_percent_steps_and_restart_do_not_repeat() {
        let mut history = QuotaAlertHistory::default();
        let reset = Some(18_000);
        let alerts: Vec<_> = (4..=100)
            .rev()
            .filter_map(|pct| scan(&mut history, pct as f32, reset, 50))
            .collect();
        assert_eq!(alerts, [15]);
        let mut history: QuotaAlertHistory =
            serde_json::from_slice(&serde_json::to_vec(&history).unwrap()).unwrap();
        assert_eq!(scan(&mut history, 4.0, reset, 55), None);
        assert_eq!(scan(&mut history, 3.0, reset, 60), Some(3));
        for pct in [3.0, 2.0, 0.0, 16.0, 15.0] {
            assert_eq!(scan(&mut history, pct, reset, 61), None);
        }
    }

    #[test]
    fn low_quota_crossed_both_thresholds_and_real_rollover() {
        let mut history = QuotaAlertHistory::default();
        assert_eq!(scan(&mut history, 1.0, None, 50), Some(3));
        assert_eq!(scan(&mut history, 1.0, Some(18_000), 100), None);
        assert_eq!(scan(&mut history, 1.0, Some(18_400), 200), None);
        assert_eq!(scan(&mut history, 1.0, Some(19_500), 400), None);
        assert_eq!(scan(&mut history, 14.0, Some(36_000), 18_001), Some(15));
        assert_eq!(scan(&mut history, 0.0, Some(36_000), 18_002), Some(3));
    }

    #[test]
    fn low_quota_switching_windows_and_unknown_resets() {
        let mut history = QuotaAlertHistory::default();
        let snap = AiAccountSnapshot {
            windows: vec![window("week", 2.0, Some(90_000)), window("5h", 12.0, None)],
            updated_at_ts: 50,
            ..Default::default()
        };
        assert!(matches!(
            history.observe("a", "", &snap).1,
            Some(QuotaAlert::Window { threshold: 3, .. })
        ));
        assert!(matches!(
            history.observe("a", "5h", &snap).1,
            Some(QuotaAlert::Window { threshold: 15, .. })
        ));
        assert!(history.observe("a", "", &snap).1.is_none());
        assert!(history.observe("a", "5h", &snap).1.is_none());
        assert!(history.observe("b", "5h", &snap).1.is_some());
        assert_eq!(scan(&mut history, 16.0, None, 60), None);
        assert_eq!(scan(&mut history, 14.0, None, 61), None);
        assert_eq!(scan(&mut history, 95.0, None, 70), None);
        assert_eq!(scan(&mut history, 15.0, None, 80), Some(15));
    }
}
