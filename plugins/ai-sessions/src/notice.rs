use crate::model::{validate_thread_id, AgentProvider, AiSessionsConfig, SessionKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_TEXT_CHARS: usize = 1_000;
const MAX_EXPLICIT_SUMMARY_CHARS: usize = 120;
const MAX_CHOICES: usize = 8;
const MAX_INPUT_BYTES: usize = 32 * 1024;
const MAX_CONCLUSION_TAIL_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionNoticeKind {
    Completed,
    Question,
    Approval,
    Waiting,
    Interrupted,
    Failed,
    Application,
    Resolved,
}

impl SessionNoticeKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Completed => "已完成",
            Self::Question => "等你回复",
            Self::Approval => "等你审批",
            Self::Waiting => "等你处理",
            Self::Interrupted => "已中断",
            Self::Failed => "任务失败",
            Self::Application => "应用通知",
            Self::Resolved => "请回原对话确认",
        }
    }

    pub fn is_pending(self) -> bool {
        matches!(self, Self::Question | Self::Approval | Self::Waiting)
    }
}

/// Live observation only. It is never attached to the persisted session or its cursor cache.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionNotice {
    pub kind: SessionNoticeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(skip)]
    pub update_only: bool,
}

impl SessionNotice {
    pub fn new(kind: SessionNoticeKind, turn_id: Option<&str>, request_id: Option<&str>) -> Self {
        Self {
            kind,
            turn_id: notice_id(turn_id),
            request_id: notice_id(request_id),
            text: None,
            explicit_summary: None,
            choices: Vec::new(),
            update_only: false,
        }
    }

    pub fn with_text(mut self, raw: Option<&str>) -> Self {
        self.text = raw.and_then(plain_excerpt);
        self
    }

    pub fn with_explicit_summary(mut self, raw: Option<&str>) -> Self {
        self.explicit_summary = raw.and_then(extract_explicit_summary);
        self
    }

    /// Populate both the bounded preview excerpt and any explicit trailing `小兜：` / `Pawkit:`
    /// conclusion line from the raw complete assistant reply before head truncation.
    pub fn with_completed_reply(mut self, raw: Option<&str>) -> Self {
        self.text = raw.and_then(plain_excerpt);
        self.explicit_summary = raw.and_then(extract_explicit_summary);
        self
    }

    pub fn question(turn_id: Option<&str>, request_id: Option<&str>, payload: &Value) -> Self {
        let first = payload.pointer("/questions/0").unwrap_or(payload);
        let mut out = Self::new(SessionNoticeKind::Question, turn_id, request_id)
            .with_text(first.get("question").and_then(Value::as_str));
        if let Some(options) = first.get("options").and_then(Value::as_array) {
            for option in options.iter().take(MAX_CHOICES) {
                if let Some(label) = option
                    .get("label")
                    .and_then(Value::as_str)
                    .or(option.as_str())
                {
                    if let Some(text) = plain_excerpt(label) {
                        out.choices.push(limit_chars(&text, 72));
                    }
                }
            }
        }
        out
    }

    pub fn sanitize(&mut self) {
        self.turn_id = notice_id(self.turn_id.as_deref());
        self.request_id = notice_id(self.request_id.as_deref());
        self.text = self.text.as_deref().and_then(plain_excerpt);
        self.explicit_summary = self
            .explicit_summary
            .as_deref()
            .and_then(sanitize_explicit_summary);
        self.choices.truncate(MAX_CHOICES);
        self.choices = self
            .choices
            .iter()
            .filter_map(|s| plain_excerpt(s).map(|text| limit_chars(&text, 72)))
            .collect();
        if self.kind != SessionNoticeKind::Completed {
            self.clear_explicit_summary();
        }
        if !matches!(
            self.kind,
            SessionNoticeKind::Question | SessionNoticeKind::Completed
        ) {
            self.clear_all_content();
        }
    }

    /// Clear generic answer/question preview text without touching an explicit conclusion line.
    pub fn clear_text(&mut self) {
        self.text = None;
        self.choices.clear();
    }

    pub fn clear_explicit_summary(&mut self) {
        self.explicit_summary = None;
    }

    /// Clear both generic preview text and explicit conclusion line (e.g., on screen lock or untrusted source).
    pub fn clear_all_content(&mut self) {
        self.clear_text();
        self.clear_explicit_summary();
    }

    pub fn display_text(&self) -> Option<&str> {
        self.explicit_summary.as_deref().or(self.text.as_deref())
    }

    pub fn has_identity(&self) -> bool {
        self.turn_id.is_some() || self.request_id.is_some()
    }

    pub fn exact_key(&self, key: &SessionKey) -> Option<String> {
        let turn = if self.request_id.is_some()
            && matches!(
                key.provider,
                AgentProvider::ClaudeCode | AgentProvider::WorkBuddy
            ) {
            // These tools use a unique tool invocation ID in both hooks and transcripts.
            None
        } else {
            self.turn_id.as_deref()
        };
        self.has_identity().then(|| {
            format!(
                "ai-notice:{}:{}:{}:{}",
                key.canonical_id(),
                self.kind as u8,
                turn.unwrap_or_default(),
                self.request_id.as_deref().unwrap_or_default(),
            )
        })
    }
}

fn notice_id(id: Option<&str>) -> Option<String> {
    id.filter(|id| validate_thread_id(id)).map(str::to_owned)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderNoticePreference {
    pub complete: bool,
    pub attention: bool,
    pub preview: bool,
}

impl Default for ProviderNoticePreference {
    fn default() -> Self {
        Self {
            complete: true,
            attention: true,
            preview: true,
        }
    }
}

impl AiSessionsConfig {
    pub fn notice_preference(&self, provider: AgentProvider) -> ProviderNoticePreference {
        self.notice_preferences
            .get(provider.id_str())
            .copied()
            .unwrap_or_default()
    }

    pub fn permits_preview(&self, provider: AgentProvider) -> bool {
        self.enabled && self.preview_text && self.notice_preference(provider).preview
    }

    pub fn permits_explicit_summary(&self) -> bool {
        self.enabled && self.extract_conclusion_line
    }

    pub fn permits_notice(&self, provider: AgentProvider, kind: SessionNoticeKind) -> bool {
        let preference = self.notice_preference(provider);
        self.enabled
            && match kind {
                SessionNoticeKind::Resolved => true,
                kind if kind.is_pending() => self.notify_on_blocked && preference.attention,
                _ => self.notify_on_complete && preference.complete,
            }
    }
}

/// Render a bounded plain-text excerpt of a verified result or question.
pub fn plain_excerpt(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut heading_fallback = None;
    let mut fence = None;
    let mut hidden = None;
    let mut end = raw.len().min(MAX_INPUT_BYTES);
    while !raw.is_char_boundary(end) {
        end -= 1;
    }
    let raw = &raw[..end];
    for line in raw.lines() {
        let mut line = line.trim();
        if let Some(marker) = ["\x60\x60\x60", "~~~"]
            .into_iter()
            .find(|marker| line.starts_with(marker))
        {
            if fence.is_none() {
                fence = Some(marker);
            } else if fence == Some(marker) {
                fence = None;
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        if let Some(tag) = ["<analysis>", "<thinking>", "<reasoning>"]
            .into_iter()
            .find(|tag| line.starts_with(tag))
        {
            let closing = match tag {
                "<analysis>" => "</analysis>",
                "<thinking>" => "</thinking>",
                _ => "</reasoning>",
            };
            if let Some(end_idx) = line.find(closing) {
                line = line[end_idx + closing.len()..].trim();
                if line.is_empty() {
                    continue;
                }
            } else {
                hidden = Some(closing);
                continue;
            }
        }
        if let Some(tag) = hidden {
            if let Some(end_idx) = line.find(tag) {
                hidden = None;
                line = line[end_idx + tag.len()..].trim();
                if line.is_empty() {
                    continue;
                }
            } else {
                continue;
            }
        }
        if line.is_empty() || line.chars().all(|c| matches!(c, '-' | '=' | '*')) {
            continue;
        }
        let heading = line.starts_with("# ") || line.starts_with("## ") || line.starts_with("### ");
        let line = line.trim_start_matches(['#', '>', ' ']);
        let line = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .unwrap_or(line);
        let plain = strip_inline_markdown(line);
        if !plain.is_empty() {
            if heading {
                heading_fallback.get_or_insert(plain);
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&plain);
        }
        if out.len() > MAX_TEXT_CHARS * 4 {
            break;
        }
    }
    if out.is_empty() {
        out = heading_fallback.unwrap_or_default();
    }
    (!out.is_empty()).then(|| limit_chars(&out, MAX_TEXT_CHARS))
}

fn strip_inline_markdown(mut input: &str) -> String {
    let mut out = String::new();
    while !input.is_empty() {
        if input.starts_with('[') {
            if let Some(end_label) = input.find("](") {
                if let Some(end_url) = input[end_label + 2..].find(')') {
                    out.extend(input[1..end_label].chars().filter(|ch| visible_char(*ch)));
                    input = &input[end_label + 3 + end_url..];
                    continue;
                }
            }
        }
        if let Some(rest) = input
            .strip_prefix("**")
            .or_else(|| input.strip_prefix("__"))
        {
            input = rest;
            continue;
        }
        let Some(ch) = input.chars().next() else {
            break;
        };
        input = &input[ch.len_utf8()..];
        if visible_char(ch) {
            out.push(ch);
        } else if ch.is_whitespace() {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn visible_char(ch: char) -> bool {
    !ch.is_control() && !matches!(ch, '\x60' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub fn first_notice_sentence(text: &str) -> String {
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        let ends = matches!(c, '。' | '！' | '？' | '!' | '?')
            || (c == '.' && chars.peek().is_none_or(|(_, next)| next.is_whitespace()));
        if ends {
            return text[..index + c.len_utf8()]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn limit_chars(input: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    if let Some((end, _)) = input.char_indices().nth(limit - 1) {
        if input[end..].chars().nth(1).is_some() {
            return format!("{}…", &input[..end]);
        }
    }
    input.to_owned()
}

/// Extract an explicit trailing conclusion line (`小兜：...` / `小兜:...` / `Pawkit:...`)
/// from the end of an assistant's raw complete reply, scanning from the tail so replies longer
/// than `MAX_TEXT_CHARS` / `MAX_INPUT_BYTES` never lose their final summary line.
pub fn extract_explicit_summary(raw: &str) -> Option<String> {
    let mut start = raw.len().saturating_sub(MAX_CONCLUSION_TAIL_BYTES);
    while start < raw.len() && !raw.is_char_boundary(start) {
        start += 1;
    }
    let tail = &raw[start..];
    let last_line = tail.lines().rev().map(str::trim).find(|line| !line.is_empty())?;
    if last_line.starts_with("\x60\x60\x60")
        || last_line.starts_with("~~~")
        || last_line.starts_with("</thinking>")
        || last_line.starts_with("</analysis>")
        || last_line.starts_with("</reasoning>")
    {
        return None;
    }
    let mut candidate = last_line.trim_start_matches(['>', ' ']);
    candidate = candidate
        .strip_prefix("- ")
        .or_else(|| candidate.strip_prefix("* "))
        .unwrap_or(candidate)
        .trim();
    loop {
        let unwrapped = candidate
            .strip_prefix("**")
            .and_then(|s| s.strip_suffix("**"))
            .or_else(|| candidate.strip_prefix("__").and_then(|s| s.strip_suffix("__")))
            .or_else(|| candidate.strip_prefix('\x60').and_then(|s| s.strip_suffix('\x60')));
        match unwrapped {
            Some(inner) => candidate = inner.trim(),
            None => break,
        }
    }
    let rest = if let Some(rest) = candidate
        .strip_prefix("小兜：")
        .or_else(|| candidate.strip_prefix("小兜:"))
    {
        rest
    } else if candidate.len() >= 7
        && candidate.is_char_boundary(6)
        && candidate[..6].eq_ignore_ascii_case("pawkit")
    {
        let after = &candidate[6..];
        after.strip_prefix(':').or_else(|| after.strip_prefix('：'))?
    } else {
        return None;
    };
    sanitize_explicit_summary(rest)
}

fn sanitize_explicit_summary(raw: &str) -> Option<String> {
    let plain = strip_inline_markdown(raw);
    let trimmed = plain.trim();
    (!trimmed.is_empty()).then(|| limit_chars(trimmed, MAX_EXPLICIT_SUMMARY_CHARS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpt_skips_reasoning_fenced_code_and_link_targets() {
        let fence = "\x60\x60\x60";
        let raw = format!("<thinking>\nprivate\n</thinking>\n{fence}sh\nsecret\n{fence}\n**修好了**。 [详情](https://example.com)");
        let excerpt = plain_excerpt(&raw).unwrap();
        assert_eq!(excerpt, "修好了。 详情");
        assert_eq!(first_notice_sentence(&excerpt), "修好了。");
        assert!(plain_excerpt(&format!("{fence}\nonly code\n{fence}")).is_none());
        assert_eq!(
            plain_excerpt("<thinking>private</thinking> 真正回复。").as_deref(),
            Some("真正回复。")
        );
        assert_eq!(limit_chars("abc", 0), "");
        assert_eq!(
            plain_excerpt(&"猫🐾".repeat(1_001))
                .unwrap()
                .chars()
                .count(),
            1_000
        );
    }

    #[test]
    fn explicit_summary_survives_long_replies_strips_links_and_ignores_middle_or_fences() {
        let long_prefix = "这是一段很长的前置分析说明，用来超过一千字符与三十二千字节截断边界。\n".repeat(450);
        assert!(long_prefix.len() > MAX_INPUT_BYTES);
        let raw = format!(
            "{long_prefix}\n小兜：发现 2 个问题，日程重复提醒优先处理 [详情](https://evil.example)\n\n"
        );
        let notice = SessionNotice::new(SessionNoticeKind::Completed, Some("turn-1"), None)
            .with_completed_reply(Some(&raw));
        assert!(notice.text.is_some());
        assert_eq!(
            notice.explicit_summary.as_deref(),
            Some("发现 2 个问题，日程重复提醒优先处理 详情")
        );

        // Bold, blockquote, list and English prefix variants
        assert_eq!(
            extract_explicit_summary("分析完毕。\n**小兜：打包通过，可验收**").as_deref(),
            Some("打包通过，可验收")
        );
        assert_eq!(
            extract_explicit_summary("Done.\n> Pawkit: All 12 tests passed").as_deref(),
            Some("All 12 tests passed")
        );
        assert_eq!(
            extract_explicit_summary("Done.\n- PAWKIT：准备发布").as_deref(),
            Some("准备发布")
        );

        // Middle mention followed by normal text must NOT trigger
        assert_eq!(
            extract_explicit_summary("小兜：这不是最后一行\n正常结尾说明。"),
            None
        );

        // Fenced code block at the end must NOT trigger
        let fence = "\x60\x60\x60";
        assert_eq!(
            extract_explicit_summary(&format!("{fence}\n小兜：代码块里的示例\n{fence}")),
            None
        );

        // clear_text keeps explicit_summary; clear_all_content wipes both
        let mut n = notice;
        n.clear_text();
        assert!(n.text.is_none());
        assert_eq!(
            n.explicit_summary.as_deref(),
            Some("发现 2 个问题，日程重复提醒优先处理 详情")
        );
        n.clear_all_content();
        assert!(n.explicit_summary.is_none());
    }
}
