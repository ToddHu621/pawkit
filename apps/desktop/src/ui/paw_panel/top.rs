//! 固定在屏幕顶部或自由悬浮的百宝袋视口。

use super::{PawBagPendingItem, PawTab, WeatherPairSnapshot};
use crate::assist::bluetooth::BtDevice;
use crate::assist::stock_watch::StockStateSnapshot;
use eframe::egui::{Pos2, Rect};

mod ai_widgets;
mod interaction;
mod layout;
pub(crate) mod mini_widgets;
mod notices_hud;
mod surface_paint;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(super) use ai_widgets::{
    agent_provider_sort_rank, agent_provider_to_ai_provider, ai_provider_to_agent_provider,
    paint_agent_provider_emblem,
};
pub(crate) use mini_widgets::pick_capsule_wireless_devices;

const NOTICE_ICON_WIDTH: f32 = 26.0;
const NOTICE_GAP: f32 = 4.0;
const CAPSULE_EDGE_INSET: f32 = 11.0;
const COMPACT_HUD_MIN_WIDTH: f32 = 168.0;
const COMPACT_HUD_MAX_WIDTH: f32 = 268.0;
const COMPACT_VOLUME_HUD_WIDTH: f32 = 216.0;

struct CapsuleExtras<'a> {
    weather: &'a WeatherPairSnapshot,
    bt_devices: &'a [BtDevice],
    sys_bat: Option<(u8, bool)>,
    ai_quota_snapshot: Option<&'a crate::assist::ai_quota::AiQuotaStateSnapshot>,
    ai_low_quota_acked: Option<&'a std::collections::HashMap<String, Option<i64>>>,
    ai_selected_windows: Option<&'a std::collections::HashMap<String, String>>,
    ai_sessions_snapshot: Option<&'a crate::assist::ai_sessions::AgentSessionSnapshot>,
    ai_session_completed_acked: Option<&'a std::collections::HashMap<String, i64>>,
    stock_snapshot: Option<&'a StockStateSnapshot>,
    plugin_capsules: &'a [(String, pawkit_core::CapsuleSummary)],
    toolbox_state: Option<&'a super::toolbox_tab::ToolboxUiState>,
}

#[derive(Default)]
pub(super) struct TopCapsuleZones {
    paw_orb: Option<Rect>,
    live_action: Option<(Rect, PawBagPendingItem)>,
    live_snooze: Option<(Rect, PawBagPendingItem)>,
    live_ignore: Option<(Rect, PawBagPendingItem)>,
    live_dismiss: Option<Rect>,
    inline_close_icon: Option<Rect>,
    event_icon: Option<Rect>,
    notice_slots: Vec<Rect>,
    more_notices: Option<Rect>,
    slot_pill: Option<(Rect, PawTab)>,
    pub(super) widget_hits: Vec<(Rect, PawTab, Option<String>)>,
    plugin_hit: Option<(Rect, String)>,
    ai_session_hit: Option<Rect>,
    ai_session_orb_hits: Vec<(Rect, Option<crate::assist::ai_sessions::AgentProvider>)>,
    ai_notice_summary: Option<Rect>,
    ai_notice_count: Option<Rect>,
    ai_notice_dismiss: Option<Rect>,
    music_cover: Option<Rect>,
    music_caption: Option<Rect>,
    marquee_animating: bool,
}

impl TopCapsuleZones {
    fn notice_at(&self, pos: Pos2) -> Option<usize> {
        self.notice_slots
            .iter()
            .position(|r| r.expand(1.0).contains(pos))
    }

    fn widget_at(&self, pos: Pos2) -> Option<&(Rect, PawTab, Option<String>)> {
        self.widget_hits
            .iter()
            .find(|(r, _, _)| r.expand(2.0).contains(pos))
    }

    fn ai_session_orb_at(
        &self,
        pos: Pos2,
        pad: f32,
    ) -> Option<Option<crate::assist::ai_sessions::AgentProvider>> {
        if let Some((_, prov)) = self
            .ai_session_orb_hits
            .iter()
            .find(|(r, _)| r.contains(pos))
        {
            return Some(*prov);
        }
        if let Some((_, prov)) = self
            .ai_session_orb_hits
            .iter()
            .find(|(r, _)| r.expand(pad).contains(pos))
        {
            return Some(*prov);
        }
        self.ai_session_hit
            .filter(|r| r.expand(pad).contains(pos))
            .map(|_| None)
    }

    fn is_music_at(&self, pos: Pos2) -> bool {
        [self.music_cover, self.music_caption]
            .into_iter()
            .flatten()
            .any(|r| r.contains(pos))
    }
}
