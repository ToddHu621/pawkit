//! 公开主流大模型 Token 定价表（每百万 Token 美元价，含缓存读写与 DeepSeek 谷电时段 5 折估算）。
//!
//! 说明：仅用于本机 JSONL 会话的本地成本估算参考，不产生任何网络请求。

#[derive(Clone, Copy, Debug)]
pub struct ModelPricePerMillion {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub deepseek_offpeak: bool,
}

/// 根据模型名匹配每百万 Token 公开参考单价（USD）。未识别模型按通用中档价回退。
pub fn lookup_model_price(model: &str) -> ModelPricePerMillion {
    let m = model.trim().to_ascii_lowercase();
    if m.contains("claude") || m.contains("opus") || m.contains("sonnet") || m.contains("haiku") {
        if m.contains("opus") {
            return ModelPricePerMillion {
                input: 15.0,
                output: 75.0,
                cache_read: 1.5,
                cache_write: 18.75,
                deepseek_offpeak: false,
            };
        }
        if m.contains("haiku") {
            return ModelPricePerMillion {
                input: 0.80,
                output: 4.0,
                cache_read: 0.08,
                cache_write: 1.0,
                deepseek_offpeak: false,
            };
        }
        // Claude Sonnet 4 / 3.7 / 3.5
        return ModelPricePerMillion {
            input: 3.0,
            output: 15.0,
            cache_read: 0.30,
            cache_write: 3.75,
            deepseek_offpeak: false,
        };
    }
    if m.contains("deepseek") {
        if m.contains("reasoner") || m.contains("r1") {
            return ModelPricePerMillion {
                input: 0.55,
                output: 2.19,
                cache_read: 0.14,
                cache_write: 0.55,
                deepseek_offpeak: true,
            };
        }
        return ModelPricePerMillion {
            input: 0.27,
            output: 1.10,
            cache_read: 0.07,
            cache_write: 0.27,
            deepseek_offpeak: true,
        };
    }
    if m.contains("gemini") {
        if m.contains("pro") {
            return ModelPricePerMillion {
                input: 1.25,
                output: 10.0,
                cache_read: 0.31,
                cache_write: 1.25,
                deepseek_offpeak: false,
            };
        }
        return ModelPricePerMillion {
            input: 0.15,
            output: 0.60,
            cache_read: 0.0375,
            cache_write: 0.15,
            deepseek_offpeak: false,
        };
    }
    if m.contains("o3-mini") || m.contains("o4-mini") || m.contains("gpt-5-mini") || m.contains("4.1-mini") || m.contains("4o-mini") {
        return ModelPricePerMillion {
            input: 0.40,
            output: 1.60,
            cache_read: 0.10,
            cache_write: 0.40,
            deepseek_offpeak: false,
        };
    }
    if m.contains("gpt-5") || m.contains("codex") || m.contains("o3") || m.contains("gpt-4.1") || m.contains("gpt-4o") {
        return ModelPricePerMillion {
            input: 2.0,
            output: 8.0,
            cache_read: 0.50,
            cache_write: 2.0,
            deepseek_offpeak: false,
        };
    }
    if m.contains("glm") {
        return ModelPricePerMillion {
            input: 0.60,
            output: 2.20,
            cache_read: 0.15,
            cache_write: 0.60,
            deepseek_offpeak: false,
        };
    }
    if m.contains("kimi") || m.contains("moonshot") {
        return ModelPricePerMillion {
            input: 0.60,
            output: 2.50,
            cache_read: 0.15,
            cache_write: 0.60,
            deepseek_offpeak: false,
        };
    }
    if m.contains("qwen") {
        return ModelPricePerMillion {
            input: 0.40,
            output: 1.20,
            cache_read: 0.10,
            cache_write: 0.40,
            deepseek_offpeak: false,
        };
    }
    // 未知模型兜底估算
    ModelPricePerMillion {
        input: 1.50,
        output: 6.00,
        cache_read: 0.30,
        cache_write: 1.50,
        deepseek_offpeak: false,
    }
}

/// DeepSeek 公开谷电优惠时段：UTC 16:30–00:30（北京时间 00:30–08:30）统一按 5 折折算。
pub fn is_deepseek_utc_offpeak(utc_hour: u32, utc_min: u32) -> bool {
    let mins = utc_hour * 60 + utc_min;
    !(30..16 * 60 + 30).contains(&mins)
}

/// 根据单次调用 Token 明细估算美元成本（USD）。
pub fn estimate_cost_usd(
    model: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    utc_hm: Option<(u32, u32)>,
) -> f64 {
    let p = lookup_model_price(model);
    let mut usd = (input_tokens as f64 * p.input
        + output_tokens as f64 * p.output
        + cache_read_tokens as f64 * p.cache_read
        + cache_write_tokens as f64 * p.cache_write)
        / 1_000_000.0;
    if p.deepseek_offpeak {
        if let Some((h, m)) = utc_hm {
            if is_deepseek_utc_offpeak(h, m) {
                usd *= 0.5;
            }
        }
    }
    usd.max(0.0)
}

/// 精简展示模型短名（如 `claude-sonnet-4-20250514` → `claude-sonnet-4`）。
pub fn short_model_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "unknown".to_owned();
    }
    // 剥离尾部 8 位日期后缀 `-20250514`
    if let Some((head, tail)) = trimmed.rsplit_once('-') {
        if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit()) && !head.is_empty() {
            return head.to_owned();
        }
    }
    trimmed.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pricing_estimates_claude_cache_and_deepseek_offpeak_accurately() {
        // Claude Sonnet: 1M input ($3) + 1M output ($15) + 1M cache_read ($0.30) + 1M cache_write ($3.75) = $22.05
        let c = estimate_cost_usd("claude-sonnet-4-20250514", 1_000_000, 1_000_000, 1_000_000, 1_000_000, None);
        assert!((c - 22.05).abs() < 1e-6, "got {c}");
        assert_eq!(short_model_name("claude-sonnet-4-20250514"), "claude-sonnet-4");

        // DeepSeek peak vs off-peak (UTC 18:00 -> 50% off)
        let peak = estimate_cost_usd("deepseek-reasoner", 1_000_000, 1_000_000, 0, 0, Some((10, 0)));
        let off = estimate_cost_usd("deepseek-reasoner", 1_000_000, 1_000_000, 0, 0, Some((18, 0)));
        assert!((off - peak * 0.5).abs() < 1e-6, "peak={peak}, off={off}");
    }
}
