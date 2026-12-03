#[cfg(windows)]
use super::antigravity::{
    fetch_antigravity_with_runner, run_cli_with_timeout, win_job, AGY_CREDITS_TIMEOUT,
    AGY_USAGE_TIMEOUT, WIN_ERROR_ELEVATION_REQUIRED,
};
use super::antigravity::{
    configure_isolated_cli_command, is_electron_gui_bundle, is_interactive_oauth_prompt,
    map_cli_spawn_error, parse_antigravity_credits, parse_antigravity_snapshot,
    parse_antigravity_usage,
};
use super::web_cookie::{
    build_gemini_request_url, cursor_checksum, decode_gemini_web_response, gemini_redirect_target,
    parse_cursor_grok_response, parse_doubao_response, parse_workbuddy_response,
    validate_doubao_cookie, validate_gemini_cookie,
};
use super::{FIVE_HOURS_SECS, WEEKLY_SECS};
#[cfg(windows)]
use crate::http::FetchError;
use serde_json::{json, Value};
#[cfg(windows)]
use std::path::Path;
use std::process::Command;
#[cfg(windows)]
use std::process::Stdio;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[test]
fn cursor_grok_parser_handles_usage_reset_unified_and_rejects_invalid() {
    let now = 1_750_000_000;
    let mut payload = json!({
        "usagePercent": 19.150778,
        "hasNonZeroIncludedLimit": true,
        "currentPeriodStart": "2030-01-01T10:00:00Z",
        "nextResetTimestampUtc": "2030-01-08T10:00:00Z",
        "grokPlanLabel": "Super"
    });
    let snap = parse_cursor_grok_response(&payload, now).unwrap();
    assert_eq!(snap.plan, "Super");
    assert_eq!(snap.windows.len(), 1);
    assert_eq!(snap.windows[0].label, "本周");
    assert!((snap.windows[0].remaining_pct - 80.84922).abs() < 0.001);
    assert_eq!(snap.windows[0].window_secs, Some(WEEKLY_SECS));
    assert!(snap.windows[0].reset_at_ts.is_some());

    payload["usagePercent"] = json!(0);
    assert_eq!(
        parse_cursor_grok_response(&payload, now).unwrap().windows[0].remaining_pct,
        100.0
    );
    payload["usagePercent"] = json!("100");
    payload["isUnified"] = json!(true);
    let unified = parse_cursor_grok_response(&payload, now).unwrap();
    assert_eq!(unified.windows[0].remaining_pct, 0.0);
    assert_eq!(unified.windows[0].label, "共享周额度");

    for bad in [
        Value::Null,
        json!({}),
        json!({"usagePercent": null}),
        json!({"usagePercent": -1}),
        json!({"usagePercent": 101}),
        json!({"usagePercent": 0, "hasNonZeroIncludedLimit": false}),
        json!({"usagePercent": 0, "usesPooledEnterpriseAllowance": true}),
    ] {
        assert!(parse_cursor_grok_response(&bad, now).is_err());
    }

    // 校验 checksum 编码规则与客户端一致
    assert_eq!(
        cursor_checksum("synthetic-machine", 1_790_000_000_000),
        "9cbI1oq_synthetic-machine"
    );
}

#[test]
fn gemini_web_parser_strips_xssi_prefix_and_rejects_signed_out() {
    let now = 1_750_000_000;
    let payload = json!([{
        "data": {
            "viewer": {
                "rpcs": {
                    "getUsageInfo": {
                        "subscriptionTier": "TIER1",
                        "pools": [
                            {
                                "poolType": "GXU_FIVE_HOURLY",
                                "percentageUsed": 0.24,
                                "gxu": { "windowRefreshesAt": "2030-01-01T08:24:11Z" }
                            },
                            {
                                "poolType": "GXU_WEEKLY",
                                "percentageUsed": 0.01786011,
                                "gxu": { "windowRefreshesAt": "2030-01-04T03:24:11Z" }
                            }
                        ]
                    }
                }
            }
        }
    }]);
    let prefixed = format!(")]}}'\n{payload}");
    let snap = decode_gemini_web_response(&prefixed, now).unwrap();
    assert_eq!(snap.plan, "AI Pro");
    assert_eq!(snap.windows.len(), 2);
    assert_eq!(snap.windows[0].label, "5 小时");
    assert_eq!(snap.windows[0].window_secs, Some(FIVE_HOURS_SECS));
    assert!((snap.windows[0].remaining_pct - 76.0).abs() < 0.01);
    assert_eq!(snap.windows[0].reset_at_ts, Some(1_893_486_251));
    assert_eq!(snap.windows[1].label, "本周");
    assert_eq!(snap.windows[1].window_secs, Some(WEEKLY_SECS));
    assert!((snap.windows[1].remaining_pct - 98.21399).abs() < 0.001);

    // 未登录 / HTML 登录页 / 空 pools 必须拒绝
    for bad in [
        r#"[{"data":{"viewer":null}}]"#,
        r#"[{"data":{}}]"#,
        "{}",
        "[]",
        "<html>Sign in</html>",
        r#"[{"data":{"viewer":{"rpcs":{"getUsageInfo":{"pools":[]}}}}}]"#,
    ] {
        assert!(decode_gemini_web_response(bad, now).is_err());
    }

    // Cookie 与重定向校验
    assert_eq!(
        validate_gemini_cookie("Cookie: SID=abc; __Secure-1PSID=def").unwrap(),
        "SID=abc; __Secure-1PSID=def"
    );
    assert!(validate_gemini_cookie("foo=bar").is_err());
    assert!(validate_gemini_cookie("SID=abc\r\nX-Evil: 1").is_err());
    let start_url = build_gemini_request_url(Some("user@example.com"));
    assert!(gemini_redirect_target(&start_url, "?authuser=0").is_some());
    assert!(gemini_redirect_target(&start_url, "https://accounts.google.com/signin").is_none());
    assert!(
        gemini_redirect_target(&start_url, "https://gemini.google.com.evil.test/").is_none()
    );
}

#[test]
fn doubao_parser_handles_5h_weekly_exhausted_and_incentive() {
    let now = 1_750_000_000;
    let payload = json!({
        "code": 0,
        "data": {
            "current_subscription": {
                "display": {
                    "short_name": "豆包 Pro 会员"
                }
            },
            "window_limit_section": {
                "window_limit_groups": [{
                    "window_limits": [
                        {
                            "window_type": 1,
                            "used_percent": 35,
                            "end_time": 1_893_486_251_000_i64
                        },
                        {
                            "window_type": 2,
                            "used_amount": "1,200",
                            "total_amount": "2,000",
                            "end_time": 1_893_900_000_i64
                        }
                    ]
                }]
            },
            "incentive_quota_section": {
                "window_limit_groups": [{
                    "window_limits": [{
                        "window_type": 3,
                        "usage_exhausted": true
                    }]
                }]
            }
        }
    });
    let snap = parse_doubao_response(&payload, now).unwrap();
    assert_eq!(snap.plan, "Pro 会员");
    assert_eq!(snap.windows.len(), 3);
    assert_eq!(snap.windows[0].label, "5 小时");
    assert_eq!(snap.windows[0].remaining_pct, 65.0);
    assert_eq!(snap.windows[0].reset_at_ts, Some(1_893_486_251));
    assert_eq!(snap.windows[1].label, "本周");
    assert_eq!(snap.windows[1].remaining_pct, 40.0);
    assert_eq!(snap.windows[2].label, "活动额度");
    assert_eq!(snap.windows[2].remaining_pct, 0.0);

    // 登录失效错误码与 Cookie 校验
    assert!(parse_doubao_response(&json!({"code": 710012001}), now).is_err());
    let valid_sid = format!("Cookie: sessionid={}; uid_tt=123", "a".repeat(32));
    assert!(validate_doubao_cookie(&valid_sid).is_ok());
    assert!(validate_doubao_cookie("sessionid=too-short").is_err());
}

#[test]
fn workbuddy_parser_sums_packages_and_credit_groups() {
    let now = 1_750_000_000;
    let payload = json!({
        "code": 0,
        "data": {
            "SubscriptionPackageName": "Pro 套餐",
            "Packages": [
                { "PackageCode": "base", "CycleRemainCapacity": "1200" },
                { "PackageCode": "gift", "CycleRemainCapacity": 80 }
            ],
            "CreditGroups": [
                { "Kind": "plan_base", "CycleRemainCapacity": 1000 },
                { "Kind": "addon", "CycleRemainCapacity": 200 },
                { "Kind": "plan_bonus", "CycleRemainCapacity": 50 },
                { "Kind": "benefit", "CycleRemainCapacity": 30 }
            ]
        }
    });
    let snap = parse_workbuddy_response(&payload, now).unwrap();
    assert_eq!(snap.plan, "Pro 套餐");
    let wal = snap.wallet.unwrap();
    assert_eq!(wal.remaining, 1280.0);
    assert_eq!(wal.topped_up, Some(1200.0));
    assert_eq!(wal.granted, Some(80.0));

    for bad in [
        json!({"code": 0}),
        json!({"code": 401}),
        json!({"code": 0, "data": {"Packages": [{}]}}),
        json!({"code": 0, "data": {"Packages": [{"CycleRemainCapacity": -1}]}}),
    ] {
        assert!(parse_workbuddy_response(&bad, now).is_err());
    }
    let empty = parse_workbuddy_response(&json!({"code": 0, "data": {"Packages": []}}), now)
        .unwrap();
    assert_eq!(empty.wallet.unwrap().remaining, 0.0);
}

#[test]
fn antigravity_parser_handles_windows_unavailable_and_credits() {
    let now = 1_750_000_000;
    let usage_report = json!({
        "status": "SUCCESS",
        "num_turns": 0,
        "usage": { "total_tokens": 0 },
        "command": {
            "name": "usage",
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {
                                "id": "gemini-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.875,
                                "reset_time": "2026-11-26T22:16:37Z"
                            },
                            {
                                "id": "gemini-5h",
                                "window": "5h",
                                "remaining_fraction": 0.25
                            }
                        ]
                    },
                    {
                        "name": "Claude and GPT models",
                        "buckets": [
                            {
                                "id": "3p-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.0
                            },
                            {
                                "id": "disabled-pool",
                                "disabled": true,
                                "remaining_fraction": 0.0
                            }
                        ]
                    }
                ]
            }
        }
    });
    let credits_report = json!({
        "status": "SUCCESS",
        "num_turns": 0,
        "usage": { "total_tokens": 0 },
        "command": {
            "name": "credits",
            "data": { "remaining_credits": 420.5 }
        }
    });

    let parsed = parse_antigravity_usage(&usage_report).unwrap();
    assert_eq!(parsed.windows.len(), 3);
    assert_eq!(parsed.unavailable.len(), 1);
    assert_eq!(parsed.windows[0].label, "Claude/GPT 本周");
    assert_eq!(parsed.windows[0].remaining_pct, 0.0);
    assert_eq!(parsed.windows[1].label, "Gemini 5 小时");
    assert_eq!(parsed.windows[1].remaining_pct, 25.0);
    assert_eq!(parsed.windows[2].label, "Gemini 本周");
    assert_eq!(parsed.windows[2].remaining_pct, 87.5);
    assert_eq!(parsed.windows[2].reset_at_ts, Some(1_795_731_397));

    let snap = parse_antigravity_snapshot(&usage_report, Some(&credits_report), now).unwrap();
    assert_eq!(snap.windows.len(), 3);
    assert_eq!(snap.wallet.unwrap().remaining, 420.5);

    // 拒绝伪造或非零 turn 的模型输出
    assert_eq!(
        parse_antigravity_credits(&json!({
            "status": "SUCCESS",
            "num_turns": 0,
            "command": { "name": "credits", "data": { "remaining_credits": -5 } }
        })),
        None
    );
    assert!(parse_antigravity_usage(&json!({
        "status": "SUCCESS",
        "num_turns": 1,
        "command": { "name": "usage", "data": { "groups": [] } }
    }))
    .is_err());

    // Epoch 0 占位重置时间（1970-01-01T00:00:00Z）应规范化为 None，不得展示错误 1970 时间
    let epoch_zero_report = json!({
        "status": "SUCCESS",
        "num_turns": 0,
        "usage": { "total_tokens": 0 },
        "command": {
            "name": "usage",
            "data": {
                "groups": [{
                    "name": "Claude and GPT models",
                    "buckets": [{
                        "id": "3p-5h",
                        "window": "5h",
                        "remaining_fraction": 1.0,
                        "reset_time": "1970-01-01T00:00:00Z"
                    }]
                }]
            }
        }
    });
    let parsed_zero = parse_antigravity_usage(&epoch_zero_report).unwrap();
    assert_eq!(parsed_zero.windows.len(), 1);
    assert_eq!(parsed_zero.windows[0].remaining_pct, 100.0);
    assert_eq!(parsed_zero.windows[0].reset_at_ts, None);
}

#[test]
fn electron_gui_bundle_is_excluded_from_antigravity_cli_detection() {
    let base = std::env::temp_dir().join(format!(
        "pawkit-agy-cli-guard-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let gui_dir = base.join("gui");
    let cli_dir = base.join("cli");
    std::fs::create_dir_all(&gui_dir).unwrap();
    std::fs::create_dir_all(&cli_dir).unwrap();

    let gui_exe = gui_dir.join("Antigravity.exe");
    std::fs::write(&gui_exe, b"").unwrap();
    std::fs::write(gui_dir.join("resources.pak"), b"").unwrap();
    assert!(
        is_electron_gui_bundle(&gui_exe),
        "同目录含 resources.pak 的 Electron 桌面应用不得被误判为 agy CLI"
    );

    let cli_exe = cli_dir.join("agy.exe");
    std::fs::write(&cli_exe, b"").unwrap();
    assert!(
        !is_electron_gui_bundle(&cli_exe),
        "独立 agy.exe 命令行工具应被正常识别"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn antigravity_cli_isolation_env_and_elevation_error_handling() {
    let mut cmd = Command::new("agy");
    configure_isolated_cli_command(&mut cmd);
    let envs: std::collections::HashMap<String, Option<String>> = cmd
        .get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().to_ascii_uppercase(),
                v.map(|val| val.to_string_lossy().into_owned()),
            )
        })
        .collect();

    assert_eq!(
        envs.get("AGY_CLI_DISABLE_AUTO_UPDATE")
            .and_then(|v| v.as_deref()),
        Some("true")
    );
    assert_eq!(envs.get("PATH").and_then(|v| v.as_deref()), Some(""));
    assert_eq!(envs.get("COMSPEC"), Some(&None));
    assert_eq!(envs.get("PATHEXT"), Some(&None));
    #[cfg(windows)]
    assert_eq!(
        envs.get("__COMPAT_LAYER").and_then(|v| v.as_deref()),
        Some("RunAsInvoker")
    );

    #[cfg(windows)]
    {
        let err740 = std::io::Error::from_raw_os_error(WIN_ERROR_ELEVATION_REQUIRED);
        let mapped = map_cli_spawn_error(&err740);
        assert_eq!(
            mapped.message,
            "Antigravity CLI 需要管理员权限，已跳过后台探测"
        );
        assert_eq!(mapped.cooldown_secs, 300);
    }

    let generic = std::io::Error::new(std::io::ErrorKind::NotFound, "missing");
    let mapped_generic = map_cli_spawn_error(&generic);
    assert_eq!(
        mapped_generic.message,
        "无法启动 Antigravity CLI，请检查安装状态"
    );
    assert_eq!(mapped_generic.cooldown_secs, 30);

    assert!(is_interactive_oauth_prompt(
        b"Authentication required. Please visit the URL to log in:\n  https://accounts.google.com/o/oauth2/auth?client_id=123"
    ));
    assert!(is_interactive_oauth_prompt(
        b"Open this URL in your local browser to sign in: https://example.com"
    ));
    assert!(!is_interactive_oauth_prompt(
        b"{\"status\":\"SUCCESS\",\"usage\":{}}"
    ));
}

#[cfg(windows)]
#[test]
fn win_job_blocks_grandchild_process_spawn_at_kernel_level() {
    // 使用 powershell 在 ActiveProcessLimit=1 的 Job 内尝试派生子进程，验证内核必然拦截。
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "try { Start-Process -FilePath 'where.exe' -ArgumentList 'where.exe' -Wait -NoNewWindow -ErrorAction Stop; exit 0 } catch { exit 42 }",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);

    let mut child = cmd.spawn().expect("spawn powershell test harness");
    let job = win_job::KillOnCloseJob::create_and_assign(&child)
        .expect("Windows 10/11 should create and assign ActiveProcessLimit=1 Job Object");
    let status = child.wait().expect("wait test child");
    drop(job);
    assert_eq!(
        status.code(),
        Some(42),
        "ActiveProcessLimit=1 必须在内核层拦截一切孙进程（如 rundll32 / 浏览器）启动"
    );
}

#[cfg(windows)]
#[test]
fn oauth_sniffer_kills_stdout_and_stderr_prompts_fast_and_skips_credits_and_honors_cancel() {
    assert_eq!(AGY_USAGE_TIMEOUT, Duration::from_secs(18));
    assert_eq!(AGY_CREDITS_TIMEOUT, Duration::from_secs(10));

    // 1. OAuth prompt printed on STDOUT after > 4 KiB padding kills hanging child immediately without waiting 18s
    let pad = "X".repeat(5000);
    let t0 = Instant::now();
    let err_stdout = run_cli_with_timeout(
        Path::new("powershell.exe"),
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!(
                "[Console]::Out.WriteLine('{pad}'); [Console]::Out.WriteLine('Please visit the URL to log in: https://accounts.google.com/o/oauth2/auth'); [Console]::Out.Flush(); Start-Sleep -Seconds 25"
            ),
        ],
        Duration::from_secs(18),
        None,
    )
    .expect_err("stdout OAuth prompt must abort CLI immediately");
    assert!(
        t0.elapsed() < Duration::from_secs(8),
        "stdout OAuth sniffer must abort quickly, took {:?}",
        t0.elapsed()
    );
    assert!(err_stdout.message.contains("登录状态暂不可用"));

    // 2. OAuth prompt printed on STDERR kills hanging child immediately
    let t1 = Instant::now();
    let err_stderr = run_cli_with_timeout(
        Path::new("powershell.exe"),
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::Error.WriteLine('Authentication required: open this url in your local browser'); [Console]::Error.Flush(); Start-Sleep -Seconds 25",
        ],
        Duration::from_secs(18),
        None,
    )
    .expect_err("stderr OAuth prompt must abort CLI immediately");
    assert!(t1.elapsed() < Duration::from_secs(8));
    assert!(err_stderr.message.contains("登录状态暂不可用"));

    // 3. Cancel token kills sleeping CLI child promptly (~40ms poll)
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = Arc::clone(&cancel);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        cancel_bg.store(true, Ordering::Release);
    });
    let t2 = Instant::now();
    let cancelled = run_cli_with_timeout(
        Path::new("powershell.exe"),
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Start-Sleep -Seconds 25",
        ],
        Duration::from_secs(18),
        Some(cancel.as_ref()),
    )
    .expect_err("cancel flag must terminate child process");
    assert!(
        t2.elapsed() < Duration::from_secs(5),
        "cancel should stop child promptly, took {:?}",
        t2.elapsed()
    );
    assert_eq!(cancelled.cooldown_secs, 0);

    // 4. `fetch_antigravity_with_runner`: when `/usage` fails with OAuth prompt OR timeout, `/credits` is NEVER executed;
    //    and when `/usage` succeeds, `/usage` uses 18s timeout and `/credits` uses 10s timeout.
    let mut oauth_calls = Vec::new();
    let oauth_res = fetch_antigravity_with_runner(1_800_000_000, None, |args, timeout, _| {
        oauth_calls.push((args.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(), timeout));
        Err(FetchError::msg(
            "Antigravity CLI 登录状态暂不可用，请确认已登录或网络通畅",
            300,
        ))
    });
    assert!(oauth_res.is_err());
    assert_eq!(oauth_calls.len(), 1, "OAuth failure on /usage must NEVER invoke /credits");
    assert_eq!(oauth_calls[0].1, Duration::from_secs(18));

    let mut timeout_calls = Vec::new();
    let timeout_res = fetch_antigravity_with_runner(1_800_000_000, None, |args, timeout, _| {
        timeout_calls.push((args.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(), timeout));
        Err(FetchError::msg("Antigravity 额度查询超时", 60))
    });
    assert!(timeout_res.is_err());
    assert_eq!(timeout_calls.len(), 1, "Timeout on /usage must NEVER invoke /credits");

    let mut ok_calls = Vec::new();
    let ok_res = fetch_antigravity_with_runner(1_800_000_000, None, |args, timeout, _| {
        ok_calls.push((args.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(), timeout));
        if args.contains(&"/usage") {
            Ok((
                Some(0),
                serde_json::to_vec(&json!({
                    "status": "SUCCESS",
                    "num_turns": 0,
                    "usage": { "total_tokens": 0 },
                    "command": {
                        "name": "usage",
                        "data": {
                            "groups": [{
                                "name": "Gemini",
                                "buckets": [{"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.5}]
                            }]
                        }
                    }
                }))
                .unwrap(),
                Vec::new(),
            ))
        } else {
            Ok((
                Some(0),
                serde_json::to_vec(&json!({
                    "status": "SUCCESS",
                    "num_turns": 0,
                    "usage": { "total_tokens": 0 },
                    "command": { "name": "credits", "data": { "remaining_credits": 100.0 } }
                }))
                .unwrap(),
                Vec::new(),
            ))
        }
    })
    .expect("healthy /usage + /credits should parse");
    assert_eq!(ok_calls.len(), 2);
    assert_eq!(ok_calls[0].1, Duration::from_secs(18));
    assert_eq!(ok_calls[1].1, Duration::from_secs(10));
    assert_eq!(ok_res.wallet.unwrap().remaining, 100.0);
}
