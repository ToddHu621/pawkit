use super::*;
use crate::assist::ai_sessions::{
    build_deep_link_uri, first_notice_sentence, AgentProvider, AgentSessionSnapshot,
    AiSessionsConfig, SessionKey, SessionNotice, SessionNoticeKind, SessionOrigin, SessionPhase,
    SessionTransition,
};
use crate::ui::theme::tfont_w;
use egui::{Align2, RichText};
use std::collections::VecDeque;

const MAX_RECENT: usize = 30;
const MAX_PENDING: usize = 128;
const UNCONFIRMED_AFTER_SECS: i64 = 30 * 60;

#[derive(Clone)]
pub(super) struct AiNoticeCard {
    pub key: String,
    pub session: SessionKey,
    pub notice: SessionNotice,
    pub title: String,
    pub origin: SessionOrigin,
    pub timestamp: i64,
    pub pending: bool,
    pub needs_confirmation: bool,
    presented: bool,
    observed_waiting: bool,
}

impl AiNoticeCard {
    pub fn heading(&self) -> String {
        format!("{} {}", self.session.label(), self.notice.kind.label())
    }

    pub fn summary(&self) -> String {
        let text = self
            .notice
            .explicit_summary
            .clone()
            .or_else(|| self.notice.text.as_deref().map(first_notice_sentence))
            .unwrap_or_else(|| self.title.clone());
        let heading = self.heading();
        if text.is_empty() {
            heading
        } else {
            format!("{heading} · {text}")
        }
    }

    fn return_label(&self) -> Option<String> {
        if self.needs_confirmation {
            return None;
        }
        if self.origin == SessionOrigin::Desktop && build_deep_link_uri(&self.session).is_some() {
            Some("回到原对话".into())
        } else if self.session.provider.supports_window_focus() {
            // Cline and Roo can share the same IDE host.
            let app = if self.session.provider == AgentProvider::Cline {
                "编辑器"
            } else {
                self.session.label()
            };
            Some(format!("打开 {app}"))
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AiNoticeVisibility {
    pub preview: bool,
    pub explicit_summary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AiNoticePopover {
    List,
    Detail(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AiNoticeHit {
    Popover(AiNoticePopover),
    Dismiss(String),
}

#[derive(Default)]
pub(crate) struct AiNoticeCards {
    pending: VecDeque<AiNoticeCard>,
    recent: VecDeque<AiNoticeCard>,
    resolved: VecDeque<(SessionKey, Option<String>, String)>,
    pub(super) popover: Option<AiNoticePopover>,
    pub(super) hold_key: Option<String>,
    pub(super) pressed_target: Option<AiNoticeHit>,
    pub(super) capture_started: bool,
    pub(super) locked: bool,
    listening_since: Option<i64>,
}

impl AiNoticeCards {
    fn get_mut(&mut self, key: &str) -> Option<&mut AiNoticeCard> {
        self.pending
            .iter_mut()
            .chain(&mut self.recent)
            .find(|card| card.key == key)
    }

    pub(super) fn get(&self, key: &str) -> Option<&AiNoticeCard> {
        self.pending
            .iter()
            .chain(&self.recent)
            .find(|card| card.key == key)
    }

    pub(crate) fn can_present(&self, key: &str) -> bool {
        self.get(key).is_some_and(|card| !card.needs_confirmation)
    }

    pub(crate) fn holds_banner(&self, key: &str) -> bool {
        self.hold_key.as_deref() == Some(key)
            || matches!(&self.popover, Some(AiNoticePopover::Detail(open)) if open == key)
    }

    pub(super) fn pending_count(&self) -> usize {
        if self.locked {
            0
        } else {
            self.pending.len()
        }
    }

    pub(super) fn badge_count(&self, active: Option<&str>) -> usize {
        self.pending_count()
            + active.map_or(0, |key| {
                self.recent
                    .iter()
                    .filter(|card| !card.presented && card.key != key)
                    .count()
            })
    }

    pub(super) fn mark_presented(&mut self, key: &str) {
        if let Some(card) = self.get_mut(key) {
            card.presented = true;
        }
    }

    pub(super) fn dismiss_banner(&mut self, key: &str) {
        self.mark_presented(key);
        if self.hold_key.as_deref() == Some(key) {
            self.hold_key = None;
        }
        if matches!(&self.popover, Some(AiNoticePopover::Detail(open)) if open == key) {
            self.popover = None;
            self.capture_started = false;
        }
        if matches!(
            &self.pressed_target,
            Some(AiNoticeHit::Dismiss(k)) | Some(AiNoticeHit::Popover(AiNoticePopover::Detail(k)))
                if k == key
        ) {
            self.pressed_target = None;
        }
    }

    pub(crate) fn receive(
        &mut self,
        key: String,
        transition: &SessionTransition,
        mut notice: SessionNotice,
        session: Option<&crate::assist::ai_sessions::AgentSession>,
        visibility: AiNoticeVisibility,
        now: i64,
    ) -> bool {
        if !notice.has_identity() || transition.key.thread_id.starts_with("wpn-") {
            notice.clear_all_content();
        } else {
            if !visibility.preview {
                notice.clear_text();
            }
            if !visibility.explicit_summary {
                notice.clear_explicit_summary();
            }
        }
        if notice.kind == SessionNoticeKind::Resolved {
            self.resolve(&transition.key, &notice);
            return false;
        }
        if let Some(request) = &notice.request_id {
            if self.resolved.iter().any(|(session, turn, id)| {
                session == &transition.key
                    && id == request
                    && compatible_turn(turn.as_deref(), notice.turn_id.as_deref())
            }) {
                return false;
            }
        }
        if let Some(existing) = self.get_mut(&key) {
            if existing.notice.text.is_none() {
                existing.notice.text = notice.text;
                existing.notice.choices = notice.choices;
            }
            if existing.notice.explicit_summary.is_none() {
                existing.notice.explicit_summary = notice.explicit_summary;
            }
            if let Some(session) = session {
                existing.origin = session.origin;
            }
            return false;
        }
        if notice.update_only
            || now.saturating_sub(transition.timestamp_ts) > 60
            || self
                .listening_since
                .is_some_and(|start| transition.timestamp_ts < start)
        {
            return false;
        }
        let pending = notice.kind.is_pending() && !transition.key.thread_id.starts_with("wpn-");
        if pending
            && session
                .is_some_and(|session| superseded(session, &notice, transition.timestamp_ts, false))
        {
            return false;
        }
        let title = if notice.kind == SessionNoticeKind::Completed
            && !transition.key.thread_id.starts_with("wpn-")
        {
            transition.title.trim().chars().take(100).collect()
        } else {
            String::new()
        };
        if !transition.key.thread_id.starts_with("wpn-") {
            let mut replaced_popover = false;
            self.recent.retain(|card| {
                let duplicate_wpn = card.session.provider == transition.key.provider
                    && card.session.thread_id.starts_with("wpn-")
                    && card.notice.kind == notice.kind
                    && transition.timestamp_ts.abs_diff(card.timestamp) <= 15;
                if duplicate_wpn
                    && matches!(&self.popover, Some(AiNoticePopover::Detail(open)) if open == &card.key)
                {
                    replaced_popover = true;
                }
                !duplicate_wpn
            });
            if replaced_popover {
                self.popover = Some(AiNoticePopover::Detail(key.clone()));
            }
        }
        let card = AiNoticeCard {
            key,
            session: transition.key.clone(),
            notice,
            title,
            origin: session.map_or(SessionOrigin::Unknown, |s| s.origin),
            timestamp: transition.timestamp_ts,
            pending,
            needs_confirmation: false,
            presented: false,
            observed_waiting: session.is_some_and(|s| s.phase == SessionPhase::Blocked),
        };
        if pending {
            if self.pending.len() == MAX_PENDING {
                self.pending.pop_front();
            }
            self.pending.push_back(card);
        } else {
            self.push_recent(card);
        }
        true
    }

    fn resolve(&mut self, key: &SessionKey, notice: &SessionNotice) {
        let Some(request) = &notice.request_id else {
            return;
        };
        if self.resolved.len() == MAX_PENDING {
            self.resolved.pop_front();
        }
        self.resolved
            .push_back((key.clone(), notice.turn_id.clone(), request.clone()));
        self.pending.retain(|card| {
            !(card.session == *key
                && card.notice.request_id.as_ref() == Some(request)
                && compatible_turn(notice.turn_id.as_deref(), card.notice.turn_id.as_deref()))
        });
    }

    fn push_recent(&mut self, card: AiNoticeCard) {
        if self.recent.len() == MAX_RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(card);
    }

    pub(crate) fn reconcile(
        &mut self,
        config: &AiSessionsConfig,
        snap: &AgentSessionSnapshot,
        now: i64,
        locked: bool,
    ) {
        if !config.enabled {
            *self = Self::default();
            return;
        }
        self.listening_since.get_or_insert(now);
        self.locked = locked;
        if locked {
            self.popover = None;
            self.hold_key = None;
            self.pressed_target = None;
        }
        for cards in [&mut self.pending, &mut self.recent] {
            cards.retain(|card| {
                config.permits_notice(card.session.provider, card.notice.kind)
                    && (config.show_non_desktop_sessions
                        || !matches!(card.origin, SessionOrigin::Cli | SessionOrigin::Ide))
            });
            for card in cards {
                if locked {
                    card.notice.clear_all_content();
                } else {
                    if !config.permits_preview(card.session.provider) {
                        card.notice.clear_text();
                    }
                    if !config.permits_explicit_summary() {
                        card.notice.clear_explicit_summary();
                    }
                }
            }
        }
        let mut stale = Vec::new();
        self.pending.retain_mut(|card| {
            let session = snap.sessions.iter().find(|s| s.key == card.session);
            if let Some(session) = session {
                card.origin = session.origin;
                if superseded(session, &card.notice, card.timestamp, card.observed_waiting) {
                    return false;
                }
                card.observed_waiting |= session.phase == SessionPhase::Blocked;
            }
            let disconnected = session.is_none() && now.saturating_sub(card.timestamp) > 15;
            let last_confirmed =
                session.map_or(card.timestamp, |s| s.updated_at_ts.max(card.timestamp));
            let unconfirmed = now.saturating_sub(last_confirmed) > UNCONFIRMED_AFTER_SECS;
            if disconnected || unconfirmed {
                card.pending = false;
                card.needs_confirmation = true;
                card.notice.clear_all_content();
                stale.push(card.clone());
                return false;
            }
            true
        });
        for card in stale {
            self.push_recent(card);
        }
    }
}

fn compatible_turn(left: Option<&str>, right: Option<&str>) -> bool {
    left.zip(right).is_none_or(|(a, b)| a == b)
}

fn superseded(
    session: &crate::assist::ai_sessions::AgentSession,
    notice: &SessionNotice,
    at: i64,
    observed_waiting: bool,
) -> bool {
    if session.updated_at_ts < at {
        return false;
    }
    if let (Some(active), Some(request_turn)) = (&session.active_turn_id, &notice.turn_id) {
        if active != request_turn {
            // IDs can only be compared within the same source. Dependent logs may expose no turn.
            return session.updated_at_ts > at;
        }
    }
    matches!(
        session.phase,
        SessionPhase::Completed | SessionPhase::Aborted
    ) || (session.phase == SessionPhase::Running
        && (session.updated_at_ts > at || observed_waiting))
}

impl PawPanelState {
    pub(crate) fn ai_notice_keyboard_open(&self) -> bool {
        self.ai_notices.popover.is_some()
    }

    pub(super) fn render_ai_notice_popover(
        &mut self,
        ctx: &egui::Context,
        stage: Rect,
        anchor: Rect,
        opens_upward: bool,
        skin: &DesktopSkinPalette,
        out: &mut PawFrameOutput,
    ) -> Option<Rect> {
        let selected = self.ai_notices.popover.clone()?;
        let width = (stage.width() - 16.0).clamp(100.0, 342.0);
        let height = (stage.height() - anchor.height() - 16.0).clamp(72.0, 242.0);
        let x = (anchor.center().x - width / 2.0).clamp(
            stage.left() + 6.0,
            (stage.right() - width - 6.0).max(stage.left() + 6.0),
        );
        let align = if opens_upward {
            Align2::LEFT_BOTTOM
        } else {
            Align2::LEFT_TOP
        };
        let y = if opens_upward {
            anchor.top() - 6.0
        } else {
            anchor.bottom() + 6.0
        };
        let mut next = Some(selected.clone());
        let mut return_to = None;
        let response = egui::Area::new(Id::new("pawkit_ai_notice_detail"))
            .order(Order::Foreground)
            .pivot(align)
            .fixed_pos(Pos2::new(x, y))
            .constrain_to(stage)
            .fade_in(false)
            .show(ctx, |ui| {
                apply_ai_popover_visuals(ui, skin);
                egui::Frame::NONE
                    .fill(skin.surface_elevated)
                    .stroke(Stroke::new(1.0_f32, skin.stage_border))
                    .corner_radius(14.0)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_width(width - 22.0);
                        let detail = if let AiNoticePopover::Detail(key) = &selected {
                            self.ai_notices.get(key)
                        } else {
                            None
                        };
                        let heading =
                            detail.map_or_else(|| "AI 提醒".to_owned(), AiNoticeCard::heading);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(heading)
                                    .font(tfont_w(Surface::Panel, TypeRole::Callout, Weight::Semibold, 1.0))
                                    .color(skin.text_primary),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let close = ui.add(
                                        egui::Button::new(
                                            RichText::new("关闭")
                                                .font(tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, 1.0))
                                                .color(skin.text_primary),
                                        )
                                        .fill(skin.neutral_chip)
                                        .stroke(Stroke::new(1.0_f32, skin.stage_border))
                                        .corner_radius(8.0),
                                    );
                                    if !self.ai_notices.capture_started {
                                        close.request_focus();
                                    }
                                    if close.clicked() {
                                        next = None;
                                    }
                                },
                            );
                        });
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .max_height((height - 67.0).max(36.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| match selected {
                                AiNoticePopover::List => {
                                    if self.ai_notices.pending.is_empty()
                                        && self.ai_notices.recent.is_empty()
                                    {
                                        ui.label(
                                            RichText::new("没有待处理提醒")
                                                .font(tfont(Surface::Panel, TypeRole::Body, 1.0))
                                                .color(skin.text_secondary),
                                        );
                                    }
                                    for card in self
                                        .ai_notices
                                        .pending
                                        .iter()
                                        .chain(self.ai_notices.recent.iter().rev())
                                    {
                                        let label = if card.needs_confirmation {
                                            format!("{} · 请回原对话确认", card.session.label())
                                        } else {
                                            card.summary()
                                        };
                                        let clicked = ui
                                            .push_id(&card.key, |ui| {
                                                ui.add_sized(
                                                    Vec2::new(ui.available_width(), 28.0),
                                                    egui::Button::new(
                                                        RichText::new(label)
                                                            .font(tfont(Surface::Panel, TypeRole::Body, 1.0))
                                                            .color(skin.text_primary),
                                                    )
                                                    .fill(skin.stage_card_soft)
                                                    .stroke(Stroke::new(1.0_f32, skin.hairline))
                                                    .corner_radius(8.0)
                                                    .truncate(),
                                                )
                                                .clicked()
                                            })
                                            .inner;
                                        if clicked {
                                            next = Some(AiNoticePopover::Detail(card.key.clone()));
                                        }
                                    }
                                }
                                AiNoticePopover::Detail(_) => {
                                    if let Some(card) = detail {
                                        let explicit = card
                                            .notice
                                            .explicit_summary
                                            .as_deref()
                                            .filter(|_| !card.needs_confirmation);
                                        let preview = card
                                            .notice
                                            .text
                                            .as_deref()
                                            .filter(|_| !card.needs_confirmation);
                                        if let Some(summary) = explicit {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(summary)
                                                        .font(tfont_w(
                                                            Surface::Panel,
                                                            TypeRole::Body,
                                                            Weight::Medium,
                                                            1.0,
                                                        ))
                                                        .color(skin.text_primary),
                                                )
                                                .wrap(),
                                            );
                                            if let Some(full) = preview.filter(|p| *p != summary) {
                                                ui.add_space(4.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(full)
                                                            .font(tfont(
                                                                Surface::Panel,
                                                                TypeRole::Caption,
                                                                1.0,
                                                            ))
                                                            .color(skin.text_secondary),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                        } else {
                                            let body = preview.unwrap_or(
                                                if card.pending || card.needs_confirmation {
                                                    "请回原对话确认"
                                                } else {
                                                    card.title.as_str()
                                                },
                                            );
                                            if !body.is_empty() {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(body)
                                                            .font(tfont(
                                                                Surface::Panel,
                                                                TypeRole::Body,
                                                                1.0,
                                                            ))
                                                            .color(skin.text_primary),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                        }
                                        for option in &card.notice.choices {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("• {option}"))
                                                        .font(tfont(Surface::Panel, TypeRole::Caption, 1.0))
                                                        .color(skin.text_secondary),
                                                )
                                                .wrap(),
                                            );
                                        }
                                    } else {
                                        ui.label(
                                            RichText::new("请回原对话确认")
                                                .font(tfont(Surface::Panel, TypeRole::Body, 1.0))
                                                .color(skin.text_primary),
                                        );
                                    }
                                }
                            });
                        if matches!(selected, AiNoticePopover::Detail(_)) {
                            ui.separator();
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("返回提醒")
                                                .font(tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, 1.0))
                                                .color(skin.text_primary),
                                        )
                                        .fill(skin.neutral_chip)
                                        .stroke(Stroke::new(1.0_f32, skin.stage_border))
                                        .corner_radius(8.0),
                                    )
                                    .clicked()
                                {
                                    next = Some(AiNoticePopover::List);
                                }
                                if let Some(card) = detail {
                                    if let Some(label) = card.return_label() {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(label)
                                                        .font(tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, 1.0))
                                                        .color(skin.on_accent),
                                                )
                                                .fill(skin.primary_button_fill)
                                                .stroke(Stroke::NONE)
                                                .corner_radius(8.0),
                                            )
                                            .clicked()
                                        {
                                            return_to = Some(card.session.clone());
                                        }
                                    } else if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("查看会话列表")
                                                    .font(tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, 1.0))
                                                    .color(skin.on_accent),
                                            )
                                            .fill(skin.primary_button_fill)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(8.0),
                                        )
                                        .clicked()
                                    {
                                        return_to =
                                            Some(SessionKey::new(card.session.provider, ""));
                                    }
                                }
                            });
                        }
                    });
            });
        self.ai_notices.capture_started = true;
        if let Some(key) = return_to {
            if let AiNoticePopover::Detail(card_key) = &selected {
                if self.reminder_dispatch_key.as_deref() == Some(card_key.as_str()) {
                    self.ai_notices.dismiss_banner(card_key);
                    self.reminder_dispatch_key = None;
                    out.commands.push(StageCommand::DismissReminder {
                        id: card_key.clone(),
                    });
                }
            }
            if key.thread_id.is_empty() {
                self.open_ai_sessions_tab_for(Some(key.provider));
                out.commands.push(StageCommand::SetPawTab(PawTab::AiQuota));
            } else {
                out.commands.push(StageCommand::OpenAiSession {
                    provider: key.provider.id_str().to_string(),
                    thread_id: key.thread_id,
                });
            }
            next = None;
        }
        self.ai_notices.popover = next;
        Some(response.response.rect.intersect(stage))
    }
}

fn apply_ai_popover_visuals(ui: &mut egui::Ui, skin: &DesktopSkinPalette) {
    let v = ui.visuals_mut();
    v.dark_mode = skin.is_dark;
    v.override_text_color = Some(skin.text_primary);
    v.panel_fill = skin.surface_elevated;
    v.window_fill = skin.surface_elevated;
    v.faint_bg_color = skin.stage_card_soft;
    v.extreme_bg_color = skin.segmented_well;
    v.widgets.noninteractive.bg_fill = skin.surface_elevated;
    v.widgets.noninteractive.weak_bg_fill = skin.stage_card_soft;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, skin.hairline);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, skin.text_primary);
    v.widgets.inactive.bg_fill = skin.neutral_chip;
    v.widgets.inactive.weak_bg_fill = skin.neutral_chip;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, skin.stage_border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, skin.text_primary);
    v.widgets.hovered.bg_fill = skin.neutral_chip_hover;
    v.widgets.hovered.weak_bg_fill = skin.neutral_chip_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, skin.sapphire);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, skin.text_primary);
    v.widgets.active.bg_fill = skin.selected_pill;
    v.widgets.active.weak_bg_fill = skin.selected_pill;
    v.widgets.active.bg_stroke = Stroke::new(1.2_f32, skin.sapphire);
    v.widgets.active.fg_stroke = Stroke::new(1.2_f32, skin.text_primary);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(
        provider: AgentProvider,
        round: &str,
        request: Option<&str>,
        kind: SessionNoticeKind,
        text: Option<&str>,
    ) -> (SessionTransition, String) {
        let session = SessionKey::new(provider, "same-name");
        let notice = SessionNotice::new(kind, Some(round), request).with_text(text);
        let key = notice.exact_key(&session).unwrap();
        let transition = SessionTransition {
            key: session,
            to: if kind.is_pending() {
                SessionPhase::Blocked
            } else {
                SessionPhase::Completed
            },
            from: SessionPhase::Running,
            title: "同名任务".into(),
            project_name: "测试".into(),
            reason: None,
            notice: Some(notice),
            timestamp_ts: 100,
        };
        (transition, key)
    }

    #[test]
    fn concurrent_providers_and_multiple_requests_hold_exact_identity() {
        use SessionNoticeKind as Kind;
        let mut cards = AiNoticeCards::default();
        let (first, first_key) = event(
            AgentProvider::ClaudeCode,
            "round-1",
            Some("a"),
            Kind::Question,
            Some("保留配置吗？"),
        );
        let (second, second_key) = event(
            AgentProvider::ClaudeCode,
            "round-1",
            Some("b"),
            Kind::Question,
            Some("选择哪个版本？"),
        );
        let (done, done_key) = event(
            AgentProvider::GeminiCli,
            "round-1",
            None,
            Kind::Completed,
            Some("报告已经生成。"),
        );
        let all_visible = AiNoticeVisibility {
            preview: true,
            explicit_summary: true,
        };
        for (event, key) in [
            (&first, &first_key),
            (&second, &second_key),
            (&done, &done_key),
        ] {
            assert!(cards.receive(
                key.clone(),
                event,
                event.notice.clone().unwrap(),
                None,
                all_visible,
                100
            ));
        }
        cards.popover = Some(AiNoticePopover::Detail(second_key.clone()));
        let resolved = SessionNotice::new(Kind::Resolved, Some("round-1"), Some("a"));
        assert!(!cards.receive("resolved".into(), &first, resolved, None, all_visible, 101));
        assert_eq!(cards.pending_count(), 1);
        assert!(cards.get(&first_key).is_none());
        assert_eq!(
            cards.get(&second_key).unwrap().notice.text.as_deref(),
            Some("选择哪个版本？")
        );
        assert_eq!(
            cards.get(&done_key).unwrap().notice.text.as_deref(),
            Some("报告已经生成。")
        );
        assert!(cards.holds_banner(&second_key));
        assert!(!cards.receive(
            first_key,
            &first,
            first.notice.clone().unwrap(),
            None,
            all_visible,
            101
        ));
    }

    #[test]
    fn late_text_fills_one_card_and_privacy_switch_erases_every_copy() {
        use SessionNoticeKind as Kind;
        let all_visible = AiNoticeVisibility {
            preview: true,
            explicit_summary: true,
        };
        let hidden = AiNoticeVisibility {
            preview: false,
            explicit_summary: false,
        };
        let mut cards = AiNoticeCards::default();
        let (done, key) = event(AgentProvider::Codex, "round-a", None, Kind::Completed, None);
        let (next, next_key) = event(
            AgentProvider::Codex,
            "round-b",
            None,
            Kind::Completed,
            Some("第二轮结果"),
        );
        assert!(cards.receive(
            key.clone(),
            &done,
            done.notice.clone().unwrap(),
            None,
            all_visible,
            100
        ));
        cards.popover = Some(AiNoticePopover::Detail(key.clone()));
        let mut fill = done
            .notice
            .clone()
            .unwrap()
            .with_text(Some("首轮结果。后续说明。"));
        fill.update_only = true;
        assert!(!cards.receive(key.clone(), &done, fill.clone(), None, all_visible, 101));
        assert!(cards.receive(
            next_key.clone(),
            &next,
            next.notice.clone().unwrap(),
            None,
            all_visible,
            102
        ));
        assert_eq!(cards.recent.len(), 2);
        assert_eq!(
            cards.get(&key).unwrap().summary(),
            "Codex 已完成 · 首轮结果。"
        );
        assert!(cards.holds_banner(&key));

        let cfg = AiSessionsConfig {
            enabled: true,
            preview_text: true,
            ..Default::default()
        };
        cards.reconcile(&cfg, &AgentSessionSnapshot::default(), 103, true);
        assert!(cards.popover.is_none());
        assert!(cards.recent.iter().all(|card| card.notice.text.is_none()));
        cards.reconcile(&cfg, &AgentSessionSnapshot::default(), 104, false);
        assert!(!cards.receive(key.clone(), &done, fill, None, hidden, 104));
        assert!(!cards.get(&key).unwrap().summary().contains("首轮结果"));
    }

    #[test]
    fn native_card_replaces_recent_wpn_shadow_and_redirects_open_popover() {
        use SessionNoticeKind as Kind;
        let all_visible = AiNoticeVisibility {
            preview: true,
            explicit_summary: true,
        };
        let mut cards = AiNoticeCards::default();
        let wpn_session = SessionKey::new(AgentProvider::Kiro, "wpn-kiro-001");
        let wpn_notice = SessionNotice::new(Kind::Completed, Some("wpn-1-100"), None);
        let wpn_key = wpn_notice.exact_key(&wpn_session).unwrap();
        let wpn_tr = SessionTransition {
            key: wpn_session,
            title: "Agent Execution Complete".into(),
            project_name: String::new(),
            from: SessionPhase::Uncertain,
            to: SessionPhase::Completed,
            reason: None,
            notice: Some(wpn_notice.clone()),
            timestamp_ts: 200,
        };
        assert!(cards.receive(wpn_key.clone(), &wpn_tr, wpn_notice, None, all_visible, 200));
        cards.popover = Some(AiNoticePopover::Detail(wpn_key.clone()));

        let (native_tr, native_key) =
            event(AgentProvider::Kiro, "turn-1", None, Kind::Completed, Some("任务完成了。"));
        let mut native_tr = native_tr;
        native_tr.timestamp_ts = 204;
        assert!(cards.receive(
            native_key.clone(),
            &native_tr,
            native_tr.notice.clone().unwrap(),
            None,
            all_visible,
            204
        ));
        assert_eq!(cards.recent.len(), 1);
        assert!(cards.get(&wpn_key).is_none());
        assert_eq!(
            cards.popover,
            Some(AiNoticePopover::Detail(native_key))
        );
    }

    #[test]
    fn explicit_summary_survives_preview_off_and_clears_on_screen_lock() {
        use SessionNoticeKind as Kind;
        let mut cards = AiNoticeCards::default();
        let session = SessionKey::new(AgentProvider::Codex, "summary-session");
        let long_reply = format!(
            "{}\n小兜：发现 2 个问题，先修日历提醒",
            "详细审查内容。".repeat(300)
        );
        let notice = SessionNotice::new(Kind::Completed, Some("turn-9"), None)
            .with_completed_reply(Some(&long_reply));
        let key = notice.exact_key(&session).unwrap();
        let tr = SessionTransition {
            key: session,
            to: SessionPhase::Completed,
            from: SessionPhase::Running,
            title: "审查任务".into(),
            project_name: "pawkit".into(),
            reason: None,
            notice: Some(notice.clone()),
            timestamp_ts: 300,
        };
        assert!(cards.receive(
            key.clone(),
            &tr,
            notice,
            None,
            AiNoticeVisibility {
                preview: false,
                explicit_summary: true,
            },
            300
        ));
        let card = cards.get(&key).unwrap();
        assert!(card.notice.text.is_none());
        assert_eq!(
            card.notice.explicit_summary.as_deref(),
            Some("发现 2 个问题，先修日历提醒")
        );
        assert_eq!(card.summary(), "Codex 已完成 · 发现 2 个问题，先修日历提醒");

        // Reconcile with preview_text = false and extract_conclusion_line = true preserves explicit_summary
        let mut cfg = AiSessionsConfig {
            enabled: true,
            preview_text: false,
            extract_conclusion_line: true,
            ..Default::default()
        };
        cards.reconcile(&cfg, &AgentSessionSnapshot::default(), 301, false);
        assert_eq!(
            cards.get(&key).unwrap().notice.explicit_summary.as_deref(),
            Some("发现 2 个问题，先修日历提醒")
        );

        // Screen lock wipes explicit_summary too
        cards.reconcile(&cfg, &AgentSessionSnapshot::default(), 302, true);
        assert!(cards.get(&key).unwrap().notice.explicit_summary.is_none());
        assert_eq!(cards.get(&key).unwrap().summary(), "Codex 已完成 · 审查任务");

        // Disabling extract_conclusion_line also clears explicit_summary on fresh cards
        let mut cards2 = AiNoticeCards::default();
        let n2 = SessionNotice::new(Kind::Completed, Some("turn-10"), None)
            .with_completed_reply(Some(&long_reply));
        let k2 = n2.exact_key(&tr.key).unwrap();
        assert!(cards2.receive(
            k2.clone(),
            &tr,
            n2,
            None,
            AiNoticeVisibility {
                preview: false,
                explicit_summary: true,
            },
            305
        ));
        cfg.extract_conclusion_line = false;
        cards2.reconcile(&cfg, &AgentSessionSnapshot::default(), 306, false);
        assert!(cards2.get(&k2).unwrap().notice.explicit_summary.is_none());
    }
}
