use crate::claude_cache;
use crate::local_jsonl::{
    prune_local_provider_caches, read_utf8_trimmed_bom, scan_claude_local_tokens_in_roots,
    scan_codex_local_sessions_in_roots, ClaudeTokenFileCache, CodexSessionFileCache,
    CLAUDE_TOKEN_CACHE, CODEX_SESSION_CACHE, MAX_JSONL_LINE_BYTES,
};
use crate::providers::{
    merge_claude_local_sources, parse_claude_history_value, parse_kimi_usages_body,
    parse_minimax_body, parse_new_api_payload, parse_opencode_go_body, parse_sub2api_payload,
    validate_relay_base,
};
use crate::{
    format_compact_tokens, format_money, generate_unique_id, normalize_relay_site_url, plugin_meta,
    spawn_verify_account, validate_api_key_format, validate_provider_secret, AiAccent, AiAccount,
    AiAccountSnapshot, AiLocalTokenSummary, AiProvider, AiProviderGroup, AiQuotaConfig,
    AiQuotaWindow,
};
use chrono::Utc;
use pawkit_core::{PluginCategory, PluginOrigin};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn relay_site_url_normalizes_multi_pass_suffixes_and_blocks_spoofed_loopback() {
    assert_eq!(
        normalize_relay_site_url("api.example.com/v1/"),
        "https://api.example.com"
    );
    assert_eq!(
        normalize_relay_site_url("https://hub.example.org/console/token?tab=1"),
        "https://hub.example.org"
    );
    assert_eq!(
        normalize_relay_site_url("https://relay.example.com/subpath/v1/chat/completions"),
        "https://relay.example.com/subpath"
    );

    // 安全校验：精确主机匹配，拦截 `http://localhost.evil.com` 与内嵌凭据
    assert!(validate_relay_base("http://api.example.com", false).is_err());
    assert!(validate_relay_base("http://localhost.evil.com", false).is_err());
    assert!(validate_relay_base("http://127.0.0.1.nip.io", false).is_err());
    assert!(validate_relay_base("https://user:pass@api.example.com", false).is_err());
    assert!(validate_relay_base("http://127.0.0.1:3000", false).is_ok());
    assert!(validate_relay_base("http://localhost:8080", false).is_ok());
    assert!(validate_relay_base("http://[::1]:8080", false).is_ok());
    assert!(validate_api_key_format("sk-abc\ndef").is_err());
    assert!(validate_api_key_format("sk-valid-123").is_ok());
}

#[test]
fn claude_history_respects_0_to_100_scale_and_filters_expired_windows() {
    let now_ts = 1_700_010_000_i64;
    // 1% used (`fh: 1`) 必须解析为剩余 `99%`，绝不可误乘 100 变成剩余 `0%`！
    let desktop_v2 = serde_json::json!({
        "version": 2,
        "samples": [
            { "t": 1_700_009_000_000_i64, "org": "org-1", "u": { "fh": 1.0, "sd": 24.5 } }
        ]
    });
    let (_, wins) = parse_claude_history_value(&desktop_v2, now_ts).expect("valid v2");
    assert_eq!(wins.len(), 2);
    assert!((wins[0].remaining_pct - 99.0).abs() < 0.01);
    assert!((wins[1].remaining_pct - 75.5).abs() < 0.01);

    // 过期的 `five_hour` (`resets_at <= now_ts`) 应被自动剔除，仅保留未过期的 `seven_day`
    let code_json = serde_json::json!({
        "version": 1,
        "at": 1_700_009_500_i64,
        "rate_limits": {
            "five_hour": { "used_percentage": 95.0, "resets_at": 1_700_005_000_i64 },
            "seven_day": { "used_percentage": 40.0, "resets_at": 1_700_200_000_i64 }
        }
    });
    let (_, code_wins) = parse_claude_history_value(&code_json, now_ts).expect("valid code");
    assert_eq!(code_wins.len(), 1);
    assert_eq!(code_wins[0].label, "7天");
    assert!((code_wins[0].remaining_pct - 60.0).abs() < 0.01);
}

#[test]
fn new_api_and_sub2api_and_upstream_parsers_match_real_protocols() {
    // 1. New API 小额余量 `9500` raw units (`$0.019`) 绝不可膨胀为 `$9500`！
    let new_api_json = serde_json::json!({
        "code": true,
        "data": {
            "object": "token_usage",
            "total_available": 9500.0,
            "total_granted": 500_000.0,
            "total_used": 490_500.0,
            "unlimited_quota": false
        }
    });
    let new_snap = parse_new_api_payload(&new_api_json, None, 1_700_000_000).unwrap();
    let wal = new_snap.wallet.unwrap();
    assert!((wal.remaining - 0.019).abs() < 1e-6);
    assert!(!wal.unlimited);

    // 2. Sub2API `mode == "unrestricted"` + `balance: 0` 绝不可误标为 `unlimited`！
    let sub2_zero = serde_json::json!({
        "isValid": true,
        "mode": "unrestricted",
        "balance": 0.0,
        "usage": { "today": { "actual_cost": 1.25 } }
    });
    let sub2_snap = parse_sub2api_payload(&sub2_zero, 1_700_000_000).unwrap();
    let swal = sub2_snap.wallet.unwrap();
    assert!(!swal.unlimited);
    assert!((swal.remaining - 0.0).abs() < 1e-6);
    assert_eq!(swal.today_spend, Some(1.25));

    // 3. Kimi Code `used_ratio` + OpenCode Go `usage.rolling.percent` + MiniMax `general` 百分比池
    let kimi_json = serde_json::json!({
        "usages": {
            "limit_5h": { "used_ratio": 0.25, "reset_time": "2026-11-24T12:00:00Z" }
        }
    });
    let kimi_snap = parse_kimi_usages_body(&kimi_json, 1_700_000_000).unwrap();
    assert!((kimi_snap.windows[0].remaining_pct - 75.0).abs() < 0.01);

    let oc_json = serde_json::json!({
        "usage": {
            "rolling": { "status": "ok", "percent": 30, "resetsAt": "2026-11-24T12:00:00Z" }
        }
    });
    let oc_snap = parse_opencode_go_body(&oc_json, 1_700_000_000).unwrap();
    assert!((oc_snap.windows[0].remaining_pct - 70.0).abs() < 0.01);

    let mm_json = serde_json::json!({
        "base_resp": { "status_code": 0 },
        "model_remains": [
            {
                "model_name": "general",
                "current_interval_total_count": 0,
                "current_interval_usage_count": 0,
                "current_interval_remaining_percent": 64,
                "current_weekly_remaining_percent": 82
            }
        ]
    });
    let mm_snap = parse_minimax_body(&mm_json, 1_700_000_000).unwrap();
    assert_eq!(mm_snap.windows.len(), 2);
    assert!((mm_snap.windows[0].remaining_pct - 64.0).abs() < 0.01);
    assert!((mm_snap.windows[1].remaining_pct - 82.0).abs() < 0.01);
}

#[test]
fn concentric_rings_and_formatting_helpers_stay_consistent() {
    let snap = AiAccountSnapshot {
        plan: "Plus".into(),
        updated_at_ts: 1_700_000_000,
        windows: vec![
            AiQuotaWindow {
                label: "7天".into(),
                window_secs: Some(604_800),
                remaining_pct: 84.0,
                reset_at_ts: Some(1_700_200_000),
                count_detail: None,
            },
            AiQuotaWindow {
                label: "5小时".into(),
                window_secs: Some(18_000),
                remaining_pct: 42.0,
                reset_at_ts: Some(1_700_005_400),
                count_detail: None,
            },
        ],
        wallet: None,
        local_tokens: None,
    };
    let rings = snap.concentric_rings(100.0);
    assert_eq!(rings[0].0, "5小时");
    assert_eq!(rings[1].0, "7天");
    assert_eq!(format_compact_tokens(14_800), "14.8K");
    assert_eq!(format_money("¥", 28.699), "¥28.69");
    assert_eq!(format_money("¥", -4.0), "-¥4.00");
}

#[test]
fn ai_accent_palette_and_embedded_svg_icons_cover_all_providers() {
    assert_eq!(AiAccent::ALL.len(), 8);
    assert_eq!(AiProvider::DeepSeek.brand_rgb(), [77, 107, 254]);
    assert_eq!(AiProvider::Claude.brand_rgb(), [255, 116, 26]);
    assert_eq!(AiProvider::Codex.brand_rgb(), [16, 163, 127]);
    assert_eq!(AiProvider::Kiro.brand_rgb(), [142, 67, 255]);

    let legacy: AiAccount =
        serde_json::from_str(r#"{"id":"ds-1","provider":"DeepSeek","alias":"DS"}"#)
            .expect("legacy AiAccount JSON should default accent to Brand");
    assert_eq!(legacy.accent, AiAccent::Brand);
    assert_eq!(legacy.effective_rgb(), [77, 107, 254]);

    let mut custom = legacy;
    custom.accent = AiAccent::Gold;
    assert_eq!(custom.effective_rgb(), [255, 190, 0]);
    let round_trip: AiAccount =
        serde_json::from_str(&serde_json::to_string(&custom).unwrap()).unwrap();
    assert_eq!(round_trip.accent, AiAccent::Gold);

    for provider in AiProvider::ALL {
        let svg = provider.embedded_svg_icon();
        assert!(
            svg.starts_with(b"<svg"),
            "{provider:?} embedded SVG should start with <svg"
        );
    }
    assert_eq!(AiProvider::ALL.len(), 17);
}

#[test]
fn expanded_providers_preserve_serde_compat_and_secret_validation() {
    for provider in [
        AiProvider::CursorGrok,
        AiProvider::GeminiWeb,
        AiProvider::Doubao,
        AiProvider::WorkBuddy,
        AiProvider::Antigravity,
    ] {
        let encoded = serde_json::to_string(&provider).unwrap();
        let decoded: AiProvider = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, provider);
        assert!(!provider.label().is_empty());
        assert!(!provider.picker_label().is_empty());
        assert!(!provider.setup_hint().is_empty());
    }
    assert_eq!(AiProvider::CursorGrok.group(), AiProviderGroup::ApiAndPlan);
    assert_eq!(AiProvider::GeminiWeb.group(), AiProviderGroup::ApiAndPlan);
    assert_eq!(AiProvider::Doubao.group(), AiProviderGroup::ApiAndPlan);
    assert_eq!(AiProvider::WorkBuddy.group(), AiProviderGroup::LocalClient);
    assert_eq!(AiProvider::Antigravity.group(), AiProviderGroup::LocalClient);
    assert!(AiProvider::WorkBuddy.accepts_secret());
    assert!(AiProvider::WorkBuddy.secret_optional());
    assert!(AiProvider::CursorGrok.secret_optional());

    // Cookie 凭据允许分号后空格；Bearer 令牌自动剥离前缀
    assert_eq!(
        validate_provider_secret(AiProvider::GeminiWeb, "Cookie: SID=abc; __Secure-1PSID=def")
            .unwrap(),
        "SID=abc; __Secure-1PSID=def"
    );
    let sid_cookie = format!("sessionid={}; uid_tt=99", "b".repeat(32));
    assert!(validate_provider_secret(AiProvider::Doubao, &sid_cookie).is_ok());
    assert_eq!(
        validate_provider_secret(AiProvider::CursorGrok, "Bearer tok-123").unwrap(),
        "tok-123"
    );
    assert!(validate_provider_secret(AiProvider::DeepSeek, "sk-bad token").is_err());
}

#[test]
fn claude_local_merge_prefers_desktop_cache_while_retaining_local_tokens() {
    let now_ts = 1_750_000_000;
    let cache = claude_cache::ClaudeCacheSnapshot {
        updated_at_ts: now_ts - 30,
        windows: vec![AiQuotaWindow {
            label: "5 小时".into(),
            window_secs: Some(18_000),
            remaining_pct: 72.0,
            reset_at_ts: Some(now_ts + 7200),
            count_detail: None,
        }],
    };
    let tokens = AiLocalTokenSummary {
        today_tokens: 12_345,
        week_tokens: 98_765,
        ..Default::default()
    };
    let history = vec![AiQuotaWindow {
        label: "5小时".into(),
        window_secs: Some(18_000),
        remaining_pct: 80.0,
        reset_at_ts: None,
        count_detail: None,
    }];

    let merged = merge_claude_local_sources(
        Some(cache),
        Some((now_ts - 10, history)),
        Some(tokens.clone()),
        now_ts,
    )
    .unwrap();
    assert_eq!(merged.plan, "Desktop 缓存");
    assert_eq!(merged.windows[0].remaining_pct, 72.0);
    assert_eq!(merged.windows[0].reset_at_ts, Some(now_ts + 7200));
    assert_eq!(merged.local_tokens, Some(tokens.clone()));

    // 无缓存无历史时降级到纯本地 JSONL Token 统计，不伪造窗口
    let fallback = merge_claude_local_sources(None, None, Some(tokens.clone()), now_ts).unwrap();
    assert_eq!(fallback.plan, "本机会话");
    assert!(fallback.windows.is_empty());
    assert_eq!(fallback.local_tokens, Some(tokens));
}

#[test]
fn plugin_meta_matches_ai_quota_contract() {
    let meta = plugin_meta();
    assert_eq!(meta.id, "ai-quota");
    assert_eq!(meta.name, "AI 用量");
    assert_eq!(meta.category, PluginCategory::Efficiency);
    assert_eq!(meta.origin, PluginOrigin::Builtin);
    assert!(meta.has_panel);
    assert!(!meta.has_capsule);
    assert!(meta.has_settings);
}

#[test]
fn all_providers_have_valid_embedded_svg_icons() {
    assert_eq!(AiProvider::ALL.len(), 17);
    for provider in AiProvider::ALL {
        let bytes = provider.embedded_svg_icon();
        assert!(!bytes.is_empty(), "{provider:?} SVG icon must not be empty");
        let svg = std::str::from_utf8(bytes)
            .unwrap_or_else(|e| panic!("{provider:?} SVG icon must be UTF-8: {e}"));
        assert!(
            svg.contains("<svg") && svg.contains("</svg>"),
            "{provider:?} icon must contain valid <svg>...</svg> markup"
        );
    }

    // 确认各独立品牌渠道不再回退到共享或通用图标
    assert_ne!(
        AiProvider::Codex.embedded_svg_icon(),
        AiProvider::Antigravity.embedded_svg_icon()
    );
    assert_ne!(
        AiProvider::OpenCodeLocal.embedded_svg_icon(),
        AiProvider::WorkBuddy.embedded_svg_icon()
    );
    let api_distinct = [
        AiProvider::OpenRouter,
        AiProvider::CursorGrok,
        AiProvider::GeminiWeb,
        AiProvider::Doubao,
        AiProvider::Relay,
    ];
    for (i, a) in api_distinct.iter().enumerate() {
        for b in &api_distinct[i + 1..] {
            assert_ne!(
                a.embedded_svg_icon(),
                b.embedded_svg_icon(),
                "{a:?} and {b:?} must have distinct brand SVG icons"
            );
        }
    }

    // 多色品牌图标标记
    assert!(AiProvider::Kiro.icon_keeps_brand_palette());
    assert!(AiProvider::MiniMax.icon_keeps_brand_palette());
    assert!(AiProvider::WorkBuddy.icon_keeps_brand_palette());
    assert!(!AiProvider::Codex.icon_keeps_brand_palette());
    assert!(!AiProvider::GeminiWeb.icon_keeps_brand_palette());
    assert!(!AiProvider::Doubao.icon_keeps_brand_palette());
    assert!(!AiProvider::Relay.icon_keeps_brand_palette());
}

struct TempTestDir(PathBuf);

impl TempTestDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(generate_unique_id(tag));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn streaming_codex_and_claude_jsonl_handles_utf8_bom_and_filtering() {
    let dir = TempTestDir::new("ai-quota-bom");
    let now_ts = Utc::now().timestamp();
    let today_start = now_ts - 3_600;
    let yesterday_ts = now_ts - 86_400;
    let expired_week_ts = now_ts - 8 * 86_400;

    // 校验 read_utf8_trimmed_bom 原地去除 BOM
    let bom_txt = dir.path().join("bom.json");
    std::fs::write(&bom_txt, "\u{feff}{\"ok\":true}").unwrap();
    assert_eq!(read_utf8_trimmed_bom(&bom_txt).unwrap(), "{\"ok\":true}");

    // 1. Codex JSONL（含 UTF-8 BOM、重复摘要、7天外旧记录、rate_limits 过滤与非 codex limit_id）
    let codex_dir = dir.path().join("codex_sessions");
    std::fs::create_dir_all(&codex_dir).unwrap();
    let codex_file = codex_dir.join("session-1.jsonl");
    let codex_content = format!(
        "\u{feff}{{\"type\":\"noise\",\"text\":\"hello\"}}\n\
         {{\"timestamp\":{yesterday_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":100,\"cache_write_input_tokens\":50,\"output_tokens\":25}},\"total_token_usage\":{{\"total_tokens\":175}}}}}}}}\n\
         {{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":200,\"output_tokens\":100}},\"total_token_usage\":{{\"total_tokens\":475}}}}}}}}\n\
         {{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":200,\"output_tokens\":100}},\"total_token_usage\":{{\"total_tokens\":475}}}}}}}}\n\
         {{\"timestamp\":{expired_week_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":999,\"output_tokens\":1}},\"total_token_usage\":{{\"total_tokens\":1000}}}}}}}}\n\
         {{\"timestamp\":{now_ts},\"payload\":{{\"rate_limits\":{{\"limit_id\":\"codex\",\"primary\":{{\"used_percent\":30,\"window_minutes\":300,\"resets_at\":{}}},\"secondary\":{{\"used_percent\":10,\"window_minutes\":10080,\"resets_at\":{}}}}}}}}}\n\
         {{\"timestamp\":{now_ts},\"payload\":{{\"rate_limits\":{{\"limit_id\":\"other\",\"primary\":{{\"used_percent\":99,\"window_minutes\":300,\"resets_at\":{}}}}}}}}}\n",
        now_ts + 100,
        now_ts + 10_000,
        now_ts + 10_000,
    );
    std::fs::write(&codex_file, codex_content.as_bytes()).unwrap();

    let mut codex_cache = HashMap::new();
    let (summary, wins) = scan_codex_local_sessions_in_roots(
        std::slice::from_ref(&codex_dir),
        now_ts,
        today_start,
        &mut codex_cache,
    );
    let summary = summary.expect("codex summary should be present");
    assert_eq!(summary.today_tokens, 300);
    assert_eq!(summary.week_tokens, 475);
    assert_eq!(wins.len(), 2);
    assert!((wins[0].remaining_pct - 70.0).abs() < 0.01);
    assert!((wins[1].remaining_pct - 90.0).abs() < 0.01);

    // 缓存命中时推进 now_ts：已过期的 primary 窗口应被动态过滤，仅保留 secondary，且零文件重读
    let (_, wins_later) = scan_codex_local_sessions_in_roots(
        std::slice::from_ref(&codex_dir),
        now_ts + 200,
        today_start,
        &mut codex_cache,
    );
    assert_eq!(wins_later.len(), 1);
    assert!((wins_later[0].remaining_pct - 90.0).abs() < 0.01);
    assert_eq!(codex_cache.get(&codex_file).unwrap().read_calls, 1);

    // 2. Claude JSONL（含 UTF-8 BOM、非 assistant 过滤、同 msg_id 取最大值、匿名消息、7天外忽略）
    let claude_dir = dir.path().join("claude_projects");
    std::fs::create_dir_all(&claude_dir).unwrap();
    let claude_file = claude_dir.join("conv-1.jsonl");
    let claude_content = format!(
        "\u{feff}{{\"type\":\"user\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"u1\",\"usage\":{{\"input_tokens\":5000}}}}}}\n\
         {{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_1\",\"usage\":{{\"input_tokens\":100,\"output_tokens\":50}}}}}}\n\
         {{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_1\",\"usage\":{{\"input_tokens\":100,\"cache_read_input_tokens\":120,\"output_tokens\":80}}}}}}\n\
         {{\"type\":\"assistant\",\"timestamp\":{yesterday_ts},\"message\":{{\"id\":\"msg_2\",\"usage\":{{\"input_tokens\":200,\"cache_creation_input_tokens\":50,\"output_tokens\":50}}}}}}\n\
         {{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"usage\":{{\"input_tokens\":40,\"output_tokens\":10}}}}}}\n\
         {{\"type\":\"assistant\",\"timestamp\":{expired_week_ts},\"message\":{{\"id\":\"msg_old\",\"usage\":{{\"input_tokens\":9000,\"output_tokens\":1000}}}}}}\n"
    );
    std::fs::write(&claude_file, claude_content.as_bytes()).unwrap();

    let mut claude_cache = HashMap::new();
    let claude_summary = scan_claude_local_tokens_in_roots(
        std::slice::from_ref(&claude_dir),
        now_ts,
        today_start,
        &mut claude_cache,
    )
    .expect("claude summary should be present");
    // today: msg_1 (300) + anon (50) = 350; week: + msg_2 (300) = 650
    assert_eq!(claude_summary.today_tokens, 350);
    assert_eq!(claude_summary.week_tokens, 650);
}

#[test]
fn streaming_jsonl_skips_oversized_lines_without_error() {
    use std::io::Write;

    let dir = TempTestDir::new("ai-quota-oversized");
    let now_ts = Utc::now().timestamp();
    let today_start = now_ts - 3_600;

    // 构造一个包含 > 4 MB 非匹配巨型行的 Codex JSONL 文件
    let codex_dir = dir.path().join("codex");
    std::fs::create_dir_all(&codex_dir).unwrap();
    let codex_file = codex_dir.join("big.jsonl");
    {
        let mut f = std::fs::File::create(&codex_file).unwrap();
        writeln!(
            f,
            "\u{feff}{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":400,\"output_tokens\":100}},\"total_token_usage\":{{\"total_tokens\":500}}}}}}}}"
        )
        .unwrap();
        // 写入 > 4 MB 的巨型非匹配行（如巨型 base64 / 工具转储）
        f.write_all(b"{\"type\":\"tool_output\",\"blob\":\"").unwrap();
        let chunk = vec![b'A'; 64 * 1024];
        for _ in 0..((MAX_JSONL_LINE_BYTES / chunk.len()) + 2) {
            f.write_all(&chunk).unwrap();
        }
        f.write_all(b"\"}\n").unwrap();
        writeln!(
            f,
            "{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":600,\"output_tokens\":100}},\"total_token_usage\":{{\"total_tokens\":1200}}}}}}}}"
        )
        .unwrap();
    }
    let codex_len = std::fs::metadata(&codex_file).unwrap().len();
    assert!(codex_len > MAX_JSONL_LINE_BYTES as u64);

    let mut codex_cache = HashMap::new();
    let (summary, _) = scan_codex_local_sessions_in_roots(
        std::slice::from_ref(&codex_dir),
        now_ts,
        today_start,
        &mut codex_cache,
    );
    let summary = summary.expect("codex summary should parse lines around oversized line");
    assert_eq!(summary.today_tokens, 1_200);
    assert_eq!(summary.week_tokens, 1_200);
    assert_eq!(codex_cache.get(&codex_file).unwrap().parsed_offset, codex_len);

    // 构造一个包含 > 4 MB 巨型行的 Claude JSONL 文件
    let claude_dir = dir.path().join("claude");
    std::fs::create_dir_all(&claude_dir).unwrap();
    let claude_file = claude_dir.join("big-claude.jsonl");
    {
        let mut f = std::fs::File::create(&claude_file).unwrap();
        writeln!(
            f,
            "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"m1\",\"usage\":{{\"input_tokens\":250,\"output_tokens\":50}}}}}}"
        )
        .unwrap();
        f.write_all(b"{\"type\":\"tool_result\",\"content\":\"").unwrap();
        let chunk = vec![b'B'; 64 * 1024];
        for _ in 0..((MAX_JSONL_LINE_BYTES / chunk.len()) + 2) {
            f.write_all(&chunk).unwrap();
        }
        f.write_all(b"\"}\n").unwrap();
        writeln!(
            f,
            "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"m2\",\"usage\":{{\"input_tokens\":300,\"output_tokens\":100}}}}}}"
        )
        .unwrap();
    }
    let claude_len = std::fs::metadata(&claude_file).unwrap().len();
    assert!(claude_len > MAX_JSONL_LINE_BYTES as u64);

    let mut claude_cache = HashMap::new();
    let claude_summary = scan_claude_local_tokens_in_roots(
        std::slice::from_ref(&claude_dir),
        now_ts,
        today_start,
        &mut claude_cache,
    )
    .expect("claude summary should parse lines around oversized line");
    assert_eq!(claude_summary.today_tokens, 700);
    assert_eq!(claude_summary.week_tokens, 700);
    assert_eq!(
        claude_cache.get(&claude_file).unwrap().parsed_offset,
        claude_len
    );
}

#[test]
fn incremental_cache_hits_unchanged_and_appends_only_new_bytes_without_double_counting() {
    use std::io::Write;

    let dir = TempTestDir::new("ai-quota-incremental");
    let now_ts = Utc::now().timestamp();
    let today_start = now_ts - 3_600;

    // --- Codex 缓存命中、增量追加、截断重置、删除驱逐 ---
    let codex_dir = dir.path().join("codex");
    std::fs::create_dir_all(&codex_dir).unwrap();
    let codex_file = codex_dir.join("live.jsonl");
    let line1 = format!(
        "{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":100,\"output_tokens\":50}},\"total_token_usage\":{{\"total_tokens\":150}}}}}}}}\n"
    );
    std::fs::write(&codex_file, &line1).unwrap();
    let len1 = std::fs::metadata(&codex_file).unwrap().len();

    let mut codex_cache = HashMap::new();
    let (s1, _) = scan_codex_local_sessions_in_roots(
        std::slice::from_ref(&codex_dir),
        now_ts,
        today_start,
        &mut codex_cache,
    );
    assert_eq!(s1.unwrap().week_tokens, 150);
    let c1 = codex_cache.get(&codex_file).unwrap();
    assert_eq!(c1.read_calls, 1);
    assert_eq!(c1.bytes_read, len1);
    assert_eq!(c1.parsed_offset, len1);

    // 第二次扫描未变更文件：必须 0 文件 I/O 命中缓存
    let (s2, _) = scan_codex_local_sessions_in_roots(
        std::slice::from_ref(&codex_dir),
        now_ts,
        today_start,
        &mut codex_cache,
    );
    assert_eq!(s2.unwrap().week_tokens, 150);
    let c2 = codex_cache.get(&codex_file).unwrap();
    assert_eq!(c2.read_calls, 1);
    assert_eq!(c2.bytes_read, len1);

    // 追加一行新事件 + 一行重复摘要：仅从 parsed_offset 读取新增字节，不重复统计
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&codex_file)
            .unwrap();
        write!(f, "{line1}").unwrap();
        writeln!(
            f,
            "{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":200,\"output_tokens\":50}},\"total_token_usage\":{{\"total_tokens\":400}}}}}}}}"
        )
        .unwrap();
    }
    let len2 = std::fs::metadata(&codex_file).unwrap().len();
    assert!(len2 > len1);

    let (s3, _) = scan_codex_local_sessions_in_roots(
        std::slice::from_ref(&codex_dir),
        now_ts,
        today_start,
        &mut codex_cache,
    );
    assert_eq!(s3.unwrap().week_tokens, 400);
    let c3 = codex_cache.get(&codex_file).unwrap();
    assert_eq!(c3.read_calls, 2);
    assert_eq!(c3.bytes_read, len2); // 严格等于 len1 + (len2 - len1)，证明未重读旧字节
    assert_eq!(c3.parsed_offset, len2);

    // 文件被截断重写为更短内容：自动从偏移 0 重置解析
    let rewritten = format!(
        "{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":70,\"output_tokens\":30}},\"total_token_usage\":{{\"total_tokens\":100}}}}}}}}\n"
    );
    std::fs::write(&codex_file, &rewritten).unwrap();
    let len3 = std::fs::metadata(&codex_file).unwrap().len();
    assert!(len3 < len2);

    let (s4, _) = scan_codex_local_sessions_in_roots(
        std::slice::from_ref(&codex_dir),
        now_ts,
        today_start,
        &mut codex_cache,
    );
    assert_eq!(s4.unwrap().week_tokens, 100);
    assert_eq!(codex_cache.get(&codex_file).unwrap().parsed_offset, len3);

    // 文件移除后，缓存应立即驱逐失效路径
    std::fs::remove_file(&codex_file).unwrap();
    let (s5, _) = scan_codex_local_sessions_in_roots(
        std::slice::from_ref(&codex_dir),
        now_ts,
        today_start,
        &mut codex_cache,
    );
    assert!(s5.is_none());
    assert!(codex_cache.is_empty());

    // --- Claude 缓存命中、增量追加（含同 msg_id 更新最大值）、删除驱逐 ---
    let claude_dir = dir.path().join("claude");
    std::fs::create_dir_all(&claude_dir).unwrap();
    let claude_file = claude_dir.join("live-claude.jsonl");
    std::fs::write(
        &claude_file,
        format!(
            "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_a\",\"usage\":{{\"input_tokens\":100,\"output_tokens\":50}}}}}}\n"
        ),
    )
    .unwrap();
    let clen1 = std::fs::metadata(&claude_file).unwrap().len();

    let mut claude_cache = HashMap::new();
    let cs1 = scan_claude_local_tokens_in_roots(
        std::slice::from_ref(&claude_dir),
        now_ts,
        today_start,
        &mut claude_cache,
    )
    .unwrap();
    assert_eq!(cs1.week_tokens, 150);
    assert_eq!(claude_cache.get(&claude_file).unwrap().read_calls, 1);
    assert_eq!(claude_cache.get(&claude_file).unwrap().bytes_read, clen1);

    // 未变更缓存命中
    let cs2 = scan_claude_local_tokens_in_roots(
        std::slice::from_ref(&claude_dir),
        now_ts,
        today_start,
        &mut claude_cache,
    )
    .unwrap();
    assert_eq!(cs2.week_tokens, 150);
    assert_eq!(claude_cache.get(&claude_file).unwrap().read_calls, 1);

    // 增量追加：msg_a 更新为更大 token (350)，新增 msg_b (200)
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&claude_file)
            .unwrap();
        writeln!(
            f,
            "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_a\",\"usage\":{{\"input_tokens\":250,\"output_tokens\":100}}}}}}"
        )
        .unwrap();
        writeln!(
            f,
            "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_b\",\"usage\":{{\"input_tokens\":150,\"output_tokens\":50}}}}}}"
        )
        .unwrap();
    }
    let clen2 = std::fs::metadata(&claude_file).unwrap().len();
    assert!(clen2 > clen1);

    let cs3 = scan_claude_local_tokens_in_roots(
        std::slice::from_ref(&claude_dir),
        now_ts,
        today_start,
        &mut claude_cache,
    )
    .unwrap();
    assert_eq!(cs3.today_tokens, 550);
    assert_eq!(cs3.week_tokens, 550);
    let cc3 = claude_cache.get(&claude_file).unwrap();
    assert_eq!(cc3.read_calls, 2);
    assert_eq!(cc3.bytes_read, clen2);
    assert_eq!(cc3.parsed_offset, clen2);

    // 删除后驱逐缓存
    std::fs::remove_file(&claude_file).unwrap();
    let cs4 = scan_claude_local_tokens_in_roots(
        std::slice::from_ref(&claude_dir),
        now_ts,
        today_start,
        &mut claude_cache,
    );
    assert!(cs4.is_none());
    assert!(claude_cache.is_empty());
}

#[test]
fn prune_local_provider_caches_clears_disabled_providers() {
    if let Ok(mut c) = CODEX_SESSION_CACHE.lock() {
        c.insert(PathBuf::from("dummy-codex.jsonl"), CodexSessionFileCache::default());
    }
    if let Ok(mut c) = CLAUDE_TOKEN_CACHE.lock() {
        c.insert(PathBuf::from("dummy-claude.jsonl"), ClaudeTokenFileCache::default());
    }
    let disabled_cfg = AiQuotaConfig {
        enabled: false,
        accounts: Vec::new(),
        ..Default::default()
    };
    prune_local_provider_caches(&disabled_cfg);
    assert!(CODEX_SESSION_CACHE.lock().unwrap().is_empty());
    assert!(CLAUDE_TOKEN_CACHE.lock().unwrap().is_empty());
}

#[test]
fn spawn_verify_account_respects_cancel_flag_without_invoking_callback() {
    let cancel = Arc::new(AtomicBool::new(true));
    let called = Arc::new(AtomicBool::new(false));
    let called_bg = Arc::clone(&called);
    let rx = spawn_verify_account(
        AiAccount {
            provider: AiProvider::Antigravity,
            ..Default::default()
        },
        None,
        cancel,
        move || {
            called_bg.store(true, Ordering::Release);
        },
    );
    assert!(
        rx.recv_timeout(Duration::from_millis(500)).is_err(),
        "pre-cancelled verify must disconnect immediately without sending result"
    );
    assert!(!called.load(Ordering::Acquire));
}

#[test]
fn rate_limit_exponential_backoff_and_offpeak_wrap_work() {
    use crate::service::compute_rate_limit_backoff_secs;
    assert_eq!(compute_rate_limit_backoff_secs(1, 0), 120);
    assert_eq!(compute_rate_limit_backoff_secs(2, 0), 240);
    assert_eq!(compute_rate_limit_backoff_secs(3, 0), 480);
    assert_eq!(compute_rate_limit_backoff_secs(4, 0), 960);
    assert_eq!(compute_rate_limit_backoff_secs(5, 0), 1800);
    assert_eq!(compute_rate_limit_backoff_secs(8, 0), 1800);
    assert_eq!(compute_rate_limit_backoff_secs(1, 600), 600);
    assert_eq!(compute_rate_limit_backoff_secs(1, 3600), 1800);

    let mut cfg = AiQuotaConfig::default();
    assert!(!cfg.is_in_offpeak_at(2, 0));
    cfg.offpeak_enabled = true;
    cfg.offpeak_start = "00:30".into();
    cfg.offpeak_end = "08:30".into();
    assert!(cfg.is_in_offpeak_at(3, 15));
    assert!(!cfg.is_in_offpeak_at(9, 0));
    cfg.offpeak_start = "23:00".into();
    cfg.offpeak_end = "07:00".into();
    assert!(cfg.is_in_offpeak_at(23, 30));
    assert!(cfg.is_in_offpeak_at(6, 59));
    assert!(!cfg.is_in_offpeak_at(12, 0));
}
