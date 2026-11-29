//! 微内核插件声明式组件树与顶部胶囊摘要协议。

use serde::{Deserialize, Serialize};

fn default_spacer() -> f32 {
    8.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WidgetTone {
    #[default]
    Neutral,
    Accent,
    Sage,
    Sapphire,
    Coral,
    Muted,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CapsuleSummary {
    pub text: String,
    #[serde(default)]
    pub tone: WidgetTone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WidgetNode {
    Header {
        text: String,
        #[serde(default)]
        subtitle: Option<String>,
    },
    Banner {
        text: String,
        #[serde(default)]
        tone: WidgetTone,
    },
    KeyValue {
        label: String,
        value: String,
        #[serde(default)]
        tone: WidgetTone,
    },
    ProgressBar {
        label: String,
        fraction: f32,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        tone: WidgetTone,
    },
    MetricRing {
        label: String,
        value: String,
        fraction: f32,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        tone: WidgetTone,
    },
    ListItem {
        title: String,
        #[serde(default)]
        subtitle: Option<String>,
        #[serde(default)]
        badge: Option<String>,
        #[serde(default)]
        action_id: Option<String>,
        #[serde(default)]
        action_label: Option<String>,
        #[serde(default)]
        tone: WidgetTone,
    },
    Button {
        label: String,
        action_id: String,
        #[serde(default)]
        payload: Option<String>,
        #[serde(default)]
        tone: WidgetTone,
    },
    Spacer {
        #[serde(default = "default_spacer")]
        height: f32,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WidgetTree {
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub nodes: Vec<WidgetNode>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_tree_json_round_trip_preserves_all_node_variants() {
        let tree = WidgetTree {
            title: "今日健康概览".into(),
            subtitle: Some("实时同步".into()),
            nodes: vec![
                WidgetNode::Header {
                    text: "饮水与休息".into(),
                    subtitle: Some("目标 8 杯".into()),
                },
                WidgetNode::Banner {
                    text: "状态良好".into(),
                    tone: WidgetTone::Sage,
                },
                WidgetNode::KeyValue {
                    label: "下次提醒".into(),
                    value: "15 分钟后".into(),
                    tone: WidgetTone::Neutral,
                },
                WidgetNode::ProgressBar {
                    label: "喝水进度".into(),
                    fraction: 0.625,
                    detail: Some("5 / 8 杯".into()),
                    tone: WidgetTone::Sapphire,
                },
                WidgetNode::MetricRing {
                    label: "专注度".into(),
                    value: "85%".into(),
                    fraction: 0.85,
                    detail: Some("连续 2 轮".into()),
                    tone: WidgetTone::Accent,
                },
                WidgetNode::ListItem {
                    title: "起身活动".into(),
                    subtitle: Some("每 45 分钟".into()),
                    badge: Some("待完成".into()),
                    action_id: Some("complete_stretch".into()),
                    action_label: Some("已完成".into()),
                    tone: WidgetTone::Coral,
                },
                WidgetNode::Button {
                    label: "喝了一杯".into(),
                    action_id: "drink_one".into(),
                    payload: Some("250ml".into()),
                    tone: WidgetTone::Accent,
                },
                WidgetNode::Spacer { height: 12.0 },
            ],
        };

        let json = serde_json::to_string_pretty(&tree).unwrap();
        let decoded: WidgetTree = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, tree);

        // 验证缺省字段反序列化（Spacer 默认 height、tone 默认 Neutral）
        let minimal = r#"{
            "title": "精简树",
            "nodes": [
                { "kind": "banner", "text": "你好" },
                { "kind": "spacer" }
            ]
        }"#;
        let parsed: WidgetTree = serde_json::from_str(minimal).unwrap();
        assert_eq!(parsed.subtitle, None);
        assert_eq!(
            parsed.nodes,
            vec![
                WidgetNode::Banner {
                    text: "你好".into(),
                    tone: WidgetTone::Neutral,
                },
                WidgetNode::Spacer { height: 8.0 },
            ]
        );
    }

    #[test]
    fn capsule_summary_defaults_tone_to_neutral() {
        let parsed: CapsuleSummary = serde_json::from_str(r#"{"text":"5/8杯"}"#).unwrap();
        assert_eq!(parsed.text, "5/8杯");
        assert_eq!(parsed.tone, WidgetTone::Neutral);
    }
}
