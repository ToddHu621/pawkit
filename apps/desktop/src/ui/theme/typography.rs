//! 全局语义排版系统（Type System v2）。
//!
//! - 以 HarmonyOS Sans SC（Light 300 / Regular 400 / Medium 500 / Bold 700）作为全应用唯一主体无衬线字体；
//! - 经校验该字体 0–9 为原生等宽数字（570/1000 em，带 `tnum`），数值/价格/百分比/时钟统一使用主体字栈；
//! - 等宽字栈（Cascadia Mono / Consolas）仅用于 `TypeRole::Code`（色值、快捷键、密钥、路径）；
//! - 业务 UI 统一通过 `Surface × TypeRole` 获取字号、字重、行高与字距，禁止零散字号字面量。

use super::fonts::{
    Weight, DT_BOLD_FAMILY, DT_LIGHT_FAMILY, DT_MEDIUM_FAMILY, DT_REGULAR_FAMILY,
};
use eframe::egui::{
    text::{LayoutJob, TextFormat},
    Color32, FontFamily, FontId,
};

/// 六大独立视觉表面：同一语义角色共享字重与比例，仅随信息密度调整基准字阶。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    /// 设置中心（对齐 Windows 11 Fluent 2：Body 14pt / Title1 20pt）。
    Settings,
    /// 百宝袋展开态各分页（锁定 168pt 统一高度，高信息密度）。
    Panel,
    /// 百宝袋收起态顶部胶囊 / 任务栏胶囊（单行紧凑态）。
    Capsule,
    /// 百宝袋轻提醒横幅（紧凑 2 行可读性）。
    Banner,
    /// 桌宠气泡提醒（清晰 4 级层级：标题 13.5 / 正文 13 / 按钮 12 / 标签 10.5）。
    Bubble,
    /// 桌宠舞台与互动抽屉（与百宝袋对齐基准）。
    Stage,
}

impl Surface {
    pub const ALL: [Self; 6] = [
        Self::Settings,
        Self::Panel,
        Self::Capsule,
        Self::Banner,
        Self::Bubble,
        Self::Stage,
    ];
}

/// 11 个全局共享语义文字角色。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeRole {
    /// 30pt / 20pt Bold 主数值（温度、倒计时、饮水量、天气大字）。
    Display,
    /// 20pt / 13.5pt / 12.5pt Bold 次级强调数值（电量、详情现价、胶囊数据）。
    Numeral,
    /// 20pt Bold 页面大标题。
    Title1,
    /// 15pt / 13.5pt Bold 分页页眉、卡片标题、气泡/横幅主标题。
    Title2,
    /// 14pt / 13pt / 12.5pt Medium/Bold 列表主文、按钮、胶囊时钟与提醒标题。
    Headline,
    /// 14pt / 13pt / 12.5pt / 12pt Regular 正文、描述、对话、输入值。
    Body,
    /// 12.5pt / 12pt / 11.5pt 次要正文、提醒详情、胶囊标签、气泡动作按钮。
    Callout,
    /// 12pt / 11pt Regular 元信息、时间戳、证券代码、行说明。
    Footnote,
    /// 11pt / 10.5pt Medium 徽章、状态标签、Tooltip、分组角标。
    Caption,
    /// 9.5pt Regular 图表坐标刻度（仅用于数字/日期/拉丁字符）。
    Axis,
    /// 12.5pt / 11.5pt 等宽代码（色值、快捷键、密钥、路径）。
    Code,
}

impl TypeRole {
    pub const ALL: [Self; 11] = [
        Self::Display,
        Self::Numeral,
        Self::Title1,
        Self::Title2,
        Self::Headline,
        Self::Body,
        Self::Callout,
        Self::Footnote,
        Self::Caption,
        Self::Axis,
        Self::Code,
    ];
}

/// 语义角色在特定表面下的完整排版规格。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeSpec {
    /// 逻辑字号（100% 缩放下，单位 pt）。
    pub size: f32,
    /// 默认字重。
    pub weight: Weight,
    /// 行高倍数（相对 `size`）。
    pub line_height: f32,
    /// 附加字距（em 比例，正值拉宽、负值微收）。
    pub tracking_em: f32,
    /// 是否使用代码等宽字栈（Cascadia Mono / Consolas）。
    pub is_code: bool,
}

/// 返回指定表面 × 语义角色的唯一权威排版规格。
///
/// 全局仅包含 12 个逻辑字号：`9.5 / 10.5 / 11.0 / 11.5 / 12.0 / 12.5 / 13.0 / 13.5 / 14.0 / 15.0 / 20.0 / 30.0`。
pub const fn type_spec(surface: Surface, role: TypeRole) -> TypeSpec {
    use Surface as S;
    use TypeRole as R;
    use Weight as W;

    match (surface, role) {
        // ==================== 设置中心（Windows 11 Fluent 2 标准） ====================
        (S::Settings, R::Display) => TypeSpec { size: 30.0, weight: W::Bold, line_height: 1.15, tracking_em: -0.02, is_code: false },
        (S::Settings, R::Numeral) => TypeSpec { size: 20.0, weight: W::Bold, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Settings, R::Title1) => TypeSpec { size: 20.0, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Settings, R::Title2) => TypeSpec { size: 15.0, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Settings, R::Headline) => TypeSpec { size: 14.0, weight: W::Medium, line_height: 1.35, tracking_em: 0.0, is_code: false },
        (S::Settings, R::Body) => TypeSpec { size: 14.0, weight: W::Regular, line_height: 1.50, tracking_em: 0.0, is_code: false },
        (S::Settings, R::Callout) => TypeSpec { size: 12.5, weight: W::Regular, line_height: 1.45, tracking_em: 0.0, is_code: false },
        (S::Settings, R::Footnote) => TypeSpec { size: 12.0, weight: W::Regular, line_height: 1.40, tracking_em: 0.0, is_code: false },
        (S::Settings, R::Caption) => TypeSpec { size: 11.0, weight: W::Medium, line_height: 1.30, tracking_em: 0.02, is_code: false },
        (S::Settings, R::Axis) => TypeSpec { size: 10.5, weight: W::Regular, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Settings, R::Code) => TypeSpec { size: 12.5, weight: W::Regular, line_height: 1.40, tracking_em: 0.0, is_code: true },

        // ==================== 百宝袋展开态 / 桌宠舞台与互动抽屉 ====================
        (S::Panel | S::Stage, R::Display) => TypeSpec { size: 30.0, weight: W::Bold, line_height: 1.15, tracking_em: -0.02, is_code: false },
        (S::Panel | S::Stage, R::Numeral) => TypeSpec { size: 20.0, weight: W::Bold, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Panel | S::Stage, R::Title1) => TypeSpec { size: 20.0, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Panel | S::Stage, R::Title2) => TypeSpec { size: 15.0, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Panel | S::Stage, R::Headline) => TypeSpec { size: 13.0, weight: W::Medium, line_height: 1.35, tracking_em: 0.0, is_code: false },
        (S::Panel | S::Stage, R::Body) => TypeSpec { size: 12.5, weight: W::Regular, line_height: 1.50, tracking_em: 0.0, is_code: false },
        (S::Panel | S::Stage, R::Callout) => TypeSpec { size: 11.5, weight: W::Regular, line_height: 1.45, tracking_em: 0.0, is_code: false },
        (S::Panel | S::Stage, R::Footnote) => TypeSpec { size: 11.0, weight: W::Regular, line_height: 1.40, tracking_em: 0.0, is_code: false },
        (S::Panel | S::Stage, R::Caption) => TypeSpec { size: 10.5, weight: W::Medium, line_height: 1.30, tracking_em: 0.02, is_code: false },
        (S::Panel | S::Stage, R::Axis) => TypeSpec { size: 9.5, weight: W::Regular, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Panel | S::Stage, R::Code) => TypeSpec { size: 11.5, weight: W::Regular, line_height: 1.40, tracking_em: 0.0, is_code: true },

        // ==================== 百宝袋收起态胶囊 ====================
        (S::Capsule, R::Display) => TypeSpec { size: 20.0, weight: W::Bold, line_height: 1.15, tracking_em: -0.02, is_code: false },
        (S::Capsule, R::Numeral) => TypeSpec { size: 12.5, weight: W::Bold, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Capsule, R::Title1) => TypeSpec { size: 15.0, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Capsule, R::Title2) => TypeSpec { size: 13.5, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Capsule, R::Headline) => TypeSpec { size: 12.5, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Capsule, R::Body) => TypeSpec { size: 12.0, weight: W::Regular, line_height: 1.40, tracking_em: 0.0, is_code: false },
        (S::Capsule, R::Callout) => TypeSpec { size: 11.5, weight: W::Regular, line_height: 1.35, tracking_em: 0.0, is_code: false },
        (S::Capsule, R::Footnote) => TypeSpec { size: 11.0, weight: W::Regular, line_height: 1.35, tracking_em: 0.0, is_code: false },
        (S::Capsule, R::Caption) => TypeSpec { size: 10.5, weight: W::Medium, line_height: 1.25, tracking_em: 0.02, is_code: false },
        (S::Capsule, R::Axis) => TypeSpec { size: 9.5, weight: W::Regular, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Capsule, R::Code) => TypeSpec { size: 11.5, weight: W::Regular, line_height: 1.35, tracking_em: 0.0, is_code: true },

        // ==================== 百宝袋轻提醒横幅 ====================
        (S::Banner, R::Display) => TypeSpec { size: 20.0, weight: W::Bold, line_height: 1.15, tracking_em: -0.02, is_code: false },
        (S::Banner, R::Numeral) => TypeSpec { size: 13.5, weight: W::Bold, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Banner, R::Title1) => TypeSpec { size: 15.0, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Banner, R::Title2) => TypeSpec { size: 13.5, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Banner, R::Headline) => TypeSpec { size: 12.5, weight: W::Bold, line_height: 1.35, tracking_em: 0.0, is_code: false },
        (S::Banner, R::Body) => TypeSpec { size: 12.0, weight: W::Regular, line_height: 1.45, tracking_em: 0.0, is_code: false },
        (S::Banner, R::Callout) => TypeSpec { size: 11.5, weight: W::Regular, line_height: 1.40, tracking_em: 0.0, is_code: false },
        (S::Banner, R::Footnote) => TypeSpec { size: 11.0, weight: W::Regular, line_height: 1.35, tracking_em: 0.0, is_code: false },
        (S::Banner, R::Caption) => TypeSpec { size: 10.5, weight: W::Medium, line_height: 1.30, tracking_em: 0.02, is_code: false },
        (S::Banner, R::Axis) => TypeSpec { size: 9.5, weight: W::Regular, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Banner, R::Code) => TypeSpec { size: 11.5, weight: W::Regular, line_height: 1.35, tracking_em: 0.0, is_code: true },

        // ==================== 桌宠提醒气泡 ====================
        (S::Bubble, R::Display) => TypeSpec { size: 20.0, weight: W::Bold, line_height: 1.15, tracking_em: -0.02, is_code: false },
        (S::Bubble, R::Numeral) => TypeSpec { size: 13.5, weight: W::Bold, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Bubble, R::Title1) => TypeSpec { size: 15.0, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Bubble, R::Title2) => TypeSpec { size: 13.5, weight: W::Bold, line_height: 1.30, tracking_em: 0.0, is_code: false },
        (S::Bubble, R::Headline) => TypeSpec { size: 13.0, weight: W::Medium, line_height: 1.35, tracking_em: 0.0, is_code: false },
        (S::Bubble, R::Body) => TypeSpec { size: 13.0, weight: W::Regular, line_height: 1.50, tracking_em: 0.0, is_code: false },
        (S::Bubble, R::Callout) => TypeSpec { size: 12.0, weight: W::Medium, line_height: 1.40, tracking_em: 0.0, is_code: false },
        (S::Bubble, R::Footnote) => TypeSpec { size: 11.0, weight: W::Regular, line_height: 1.40, tracking_em: 0.0, is_code: false },
        (S::Bubble, R::Caption) => TypeSpec { size: 10.5, weight: W::Medium, line_height: 1.30, tracking_em: 0.02, is_code: false },
        (S::Bubble, R::Axis) => TypeSpec { size: 9.5, weight: W::Regular, line_height: 1.20, tracking_em: 0.0, is_code: false },
        (S::Bubble, R::Code) => TypeSpec { size: 11.5, weight: W::Regular, line_height: 1.35, tracking_em: 0.0, is_code: true },
    }
}

#[inline]
pub(crate) fn family_for_weight(weight: Weight) -> FontFamily {
    match weight {
        Weight::Light => FontFamily::Name(DT_LIGHT_FAMILY.into()),
        Weight::Regular => FontFamily::Name(DT_REGULAR_FAMILY.into()),
        Weight::Medium => FontFamily::Name(DT_MEDIUM_FAMILY.into()),
        Weight::Bold => FontFamily::Name(DT_BOLD_FAMILY.into()),
    }
}

/// 按语义角色生成 `FontId`（自动应用缩放倍率）。
#[inline]
pub fn tfont(surface: Surface, role: TypeRole, scale: f32) -> FontId {
    let spec = type_spec(surface, role);
    let scaled = spec.size * scale.max(0.35);
    if spec.is_code {
        FontId::monospace(scaled)
    } else {
        FontId::new(scaled, family_for_weight(spec.weight))
    }
}

/// 按语义角色生成 `FontId`，允许状态切换调整字重（例如选中态 `Regular -> Medium`）；
/// 自动执行小字护栏：逻辑字号 `< 12.0pt` 时绝不输出 `Bold`，防中文笔画粘连。
#[inline]
pub fn tfont_w(surface: Surface, role: TypeRole, weight: Weight, scale: f32) -> FontId {
    let spec = type_spec(surface, role);
    let scaled = spec.size * scale.max(0.35);
    if spec.is_code {
        return FontId::monospace(scaled);
    }
    let safe_w = match weight {
        Weight::Bold if spec.size < 12.0 => Weight::Medium,
        other => other,
    };
    FontId::new(scaled, family_for_weight(safe_w))
}

/// 按语义角色生成完整 `TextFormat`（携带规范 `line_height` 与 `extra_letter_spacing`）。
#[inline]
pub fn tformat(surface: Surface, role: TypeRole, scale: f32, color: Color32) -> TextFormat {
    let spec = type_spec(surface, role);
    let s = scale.max(0.35);
    let mut fmt = TextFormat::simple(tfont(surface, role, s), color);
    fmt.line_height = Some((spec.size * s * spec.line_height).round());
    if spec.tracking_em.abs() > f32::EPSILON {
        fmt.extra_letter_spacing = spec.size * s * spec.tracking_em;
    }
    fmt
}

/// 按语义角色与自定义字重生成完整 `TextFormat`（携带规范 `line_height` 与 `extra_letter_spacing`）。
#[inline]
pub fn tformat_w(
    surface: Surface,
    role: TypeRole,
    weight: Weight,
    scale: f32,
    color: Color32,
) -> TextFormat {
    let spec = type_spec(surface, role);
    let s = scale.max(0.35);
    let mut fmt = TextFormat::simple(tfont_w(surface, role, weight, s), color);
    fmt.line_height = Some((spec.size * s * spec.line_height).round());
    if spec.tracking_em.abs() > f32::EPSILON {
        fmt.extra_letter_spacing = spec.size * s * spec.tracking_em;
    }
    fmt
}

/// 构造带规范行高、字距、最大行数与截断省略号的中文多行 `LayoutJob`。
pub fn tjob(
    text: impl Into<String>,
    surface: Surface,
    role: TypeRole,
    scale: f32,
    color: Color32,
    max_width: f32,
    max_rows: usize,
) -> LayoutJob {
    let mut job = LayoutJob::single_section(text.into(), tformat(surface, role, scale, color));
    job.wrap.max_width = max_width.max(1.0);
    if max_rows > 0 {
        job.wrap.max_rows = max_rows;
        job.wrap.break_anywhere = true;
    }
    job
}

/// 便捷构造设置中心语义字体（100% 缩放，无额外 scale 参数）。
#[inline]
pub fn sfont(role: TypeRole) -> FontId {
    tfont(Surface::Settings, role, 1.0)
}

/// 便捷构造设置中心自定义字重语义字体。
#[inline]
pub fn sfont_w(role: TypeRole, weight: Weight) -> FontId {
    tfont_w(Surface::Settings, role, weight, 1.0)
}

/// 为大号 `Display` 数值的紧邻单位生成 0.6× 基线对齐辅助字号（如 `48` + `分钟`、`60` + `%`）。
#[inline]
pub fn display_unit_font(surface: Surface, scale: f32) -> FontId {
    let role = match surface {
        Surface::Settings => TypeRole::Callout,
        _ => TypeRole::Footnote,
    };
    tfont(surface, role, scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn type_ramp_hierarchy_minimums_and_global_count() {
        let mut distinct_sizes = BTreeSet::<i32>::new();
        for surface in Surface::ALL {
            for role in TypeRole::ALL {
                let sp = type_spec(surface, role);
                distinct_sizes.insert((sp.size * 10.0).round() as i32);

                if role == TypeRole::Axis {
                    assert!(
                        sp.size >= 9.5,
                        "{surface:?}/{role:?} axis size {} < 9.5pt",
                        sp.size
                    );
                } else {
                    assert!(
                        sp.size >= 10.5,
                        "{surface:?}/{role:?} CJK size {} < 10.5pt",
                        sp.size
                    );
                }
                if sp.size < 12.0 {
                    assert_ne!(
                        sp.weight,
                        Weight::Bold,
                        "{surface:?}/{role:?} must not use Bold under 12pt (size={})",
                        sp.size
                    );
                }
                assert!(
                    (1.10..=1.65).contains(&sp.line_height),
                    "{surface:?}/{role:?} line_height out of sane range: {}",
                    sp.line_height
                );
            }
        }

        // 全局字号严格收敛至 12 阶（原 70+）
        assert!(
            distinct_sizes.len() <= 12,
            "expected <= 12 global sizes, got {}: {:?}",
            distinct_sizes.len(),
            distinct_sizes
        );

        // 关键层级约束：设置中心 Body=14 / Title1=20；重点数值与胶囊标题加粗；气泡清晰层级
        assert_eq!(type_spec(Surface::Settings, TypeRole::Body).size, 14.0);
        assert_eq!(type_spec(Surface::Settings, TypeRole::Title1).size, 20.0);
        assert_eq!(type_spec(Surface::Panel, TypeRole::Display).size, 30.0);
        assert_eq!(type_spec(Surface::Panel, TypeRole::Display).weight, Weight::Bold);
        for surface in Surface::ALL {
            assert_eq!(type_spec(surface, TypeRole::Display).weight, Weight::Bold);
            assert_eq!(type_spec(surface, TypeRole::Numeral).weight, Weight::Bold);
        }
        assert_eq!(type_spec(Surface::Capsule, TypeRole::Headline).weight, Weight::Bold);
        assert_eq!(type_spec(Surface::Banner, TypeRole::Headline).weight, Weight::Bold);
        assert!(
            type_spec(Surface::Bubble, TypeRole::Title2).size
                / type_spec(Surface::Bubble, TypeRole::Caption).size
                >= 1.25
        );
        assert!(
            type_spec(Surface::Bubble, TypeRole::Body).size
                / type_spec(Surface::Bubble, TypeRole::Caption).size
                >= 1.20
        );

        // 12pt+ 允许输出 Bold；小字号强制保护：即便调用方传入 Bold 也不得在 < 12pt 生效
        let bold_ok = tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, 1.0);
        assert_eq!(bold_ok.family, FontFamily::Name(DT_BOLD_FAMILY.into()));
        let guarded = tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Bold, 1.0);
        assert_eq!(guarded.family, FontFamily::Name(DT_MEDIUM_FAMILY.into()));
    }

    #[test]
    fn tformat_and_tjob_apply_line_height_and_tracking() {
        let body = tformat(Surface::Bubble, TypeRole::Body, 1.0, Color32::WHITE);
        assert_eq!(body.line_height, Some(20.0)); // 13.0 * 1.5 = 19.5 -> 20.0
        assert_eq!(body.extra_letter_spacing, 0.0);

        let cap = tformat(Surface::Panel, TypeRole::Caption, 1.0, Color32::WHITE);
        assert!(cap.extra_letter_spacing > 0.15);

        let job = tjob("测试多行中文", Surface::Banner, TypeRole::Body, 1.0, Color32::WHITE, 200.0, 2);
        assert_eq!(job.wrap.max_rows, 2);
        assert!(job.wrap.break_anywhere);
    }

    /// 棘轮防回退护栏：扫描 `src/ui/**` 中遗留的字号字面量调用数，只能单调递减，最终归零。
    #[test]
    fn typography_legacy_font_call_ratchet() {
        use std::path::Path;

        fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            let Ok(rd) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                    out.push(p);
                }
            }
        }

        let ui_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui");
        let mut files = Vec::new();
        walk(&ui_root, &mut files);

        let patterns = [
            "paw_font(",
            "paw_mono_font(",
            "pfont(",
            "pmono(",
            "dfont(",
            "settings_font(",
            "settings_mono_font(",
            "stage_font(",
        ];

        let mut legacy_count = 0usize;
        for path in files {
            let norm = path.to_string_lossy().replace('\\', "/");
            if norm.ends_with("theme/fonts.rs")
                || norm.ends_with("theme/typography.rs")
                || norm.ends_with("/tests.rs")
                || norm.contains("/tests/")
            {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            // 仅统计非测试生产代码区域
            let prod = src.split("#[cfg(test)]").next().unwrap_or(&src);
            for line in prod.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") || trimmed.starts_with("fn ") || trimmed.starts_with("pub fn ") {
                    continue;
                }
                for pat in patterns {
                    legacy_count += trimmed.matches(pat).count();
                }
            }
        }

        // P5 迁移完成：生产代码中遗留字号字面量调用严格归零。
        const RATCHET_MAX: usize = 0;
        assert_eq!(
            legacy_count, RATCHET_MAX,
            "legacy font literal calls ({legacy_count}) exceeded ratchet limit ({RATCHET_MAX}); use theme::typography::tfont/sfont/tformat instead"
        );
    }
}
