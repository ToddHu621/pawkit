use super::muyu::try_acquire_muyu_audio_slot_in;
use super::*;
use chrono::{Local, NaiveDate};
use std::time::{Duration, Instant};

#[test]
fn stopwatch_tracks_elapsed_laps_fastest_slowest_and_formats_cleanly() {
    let t0 = Instant::now();
    let mut sw = StopwatchState::default();
    assert_eq!(format_stopwatch_duration(sw.elapsed_at(t0)), "00:00.00");

    sw.start_or_pause_at(t0);
    sw.record_lap_at(t0 + Duration::from_millis(3250)); // lap 1: 3.25s
    sw.record_lap_at(t0 + Duration::from_millis(5000)); // lap 2: 1.75s (fastest)
    sw.record_lap_at(t0 + Duration::from_millis(10200)); // lap 3: 5.20s (slowest)
    sw.start_or_pause_at(t0 + Duration::from_millis(12340));

    assert!(!sw.running);
    assert_eq!(
        format_stopwatch_duration(sw.elapsed_at(t0 + Duration::from_secs(99))),
        "00:12.34"
    );
    assert_eq!(sw.laps.len(), 3);
    assert_eq!(format_stopwatch_duration(sw.laps[1].split), "00:01.75");
    assert_eq!(sw.fastest_slowest_lap_indices(), (Some(1), Some(2)));
    assert_eq!(
        format_stopwatch_duration(Duration::from_secs(3661) + Duration::from_millis(90)),
        "1:01:01.09"
    );

    sw.reset();
    assert_eq!(sw.elapsed(), Duration::ZERO);
    assert!(sw.laps.is_empty());
}

#[test]
fn anniversary_computes_yearly_leap_day_countdown_and_today_accurately() {
    let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

    // 1. 每年循环的过往纪念日（下一次在明年）
    let past_yearly = AnniversaryItem {
        id: "a1".into(),
        title: "进宝回家日".into(),
        date: "2024-08-15".into(),
        repeat_yearly: true,
        kind: AnniversaryKind::Pet,
        pinned: true,
        note: String::new(),
    };
    let c1 = past_yearly.compute(today).unwrap();
    assert!(!c1.is_today);
    assert_eq!(c1.days_since, Some(837));
    assert_eq!(c1.days_until_next, 258); // 2027-08-15
    assert_eq!(c1.next_year_count, Some(3));
    assert_eq!(past_yearly.primary_badge(today), "还有 258 天");

    // 2. 就是今天周年
    let today_yearly = AnniversaryItem {
        id: "a2".into(),
        title: "周年纪念".into(),
        date: "2023-11-30".into(),
        repeat_yearly: true,
        kind: AnniversaryKind::Love,
        pinned: false,
        note: String::new(),
    };
    let c2 = today_yearly.compute(today).unwrap();
    assert!(c2.is_today);
    assert_eq!(c2.next_year_count, Some(3));
    assert_eq!(today_yearly.primary_badge(today), "第3周年");

    // 3. 2 月 29 日闰年安全折算
    let leap = AnniversaryItem {
        id: "a3".into(),
        title: "闰日生日".into(),
        date: "2024-02-29".into(),
        repeat_yearly: true,
        kind: AnniversaryKind::Birthday,
        pinned: false,
        note: String::new(),
    };
    let c3 = leap
        .compute(NaiveDate::from_ymd_opt(2027, 2, 28).unwrap())
        .unwrap();
    assert!(c3.is_today);
    assert_eq!(c3.next_year_count, Some(3));

    // 4. 非循环未来倒数日
    let countdown = AnniversaryItem {
        id: "a4".into(),
        title: "发版上线".into(),
        date: "2026-12-10".into(),
        repeat_yearly: false,
        kind: AnniversaryKind::Countdown,
        pinned: false,
        note: String::new(),
    };
    assert_eq!(countdown.primary_badge(today), "还有 10 天");
    assert_eq!(
        parse_flexible_date("2026/12/10"),
        NaiveDate::from_ymd_opt(2026, 12, 10)
    );
    assert_eq!(
        parse_flexible_date("2026年12月10日"),
        NaiveDate::from_ymd_opt(2026, 12, 10)
    );
}

#[test]
fn toolbox_store_round_trips_notes_and_anniversaries_atomically() {
    let dir = std::env::temp_dir().join(format!("pawkit-toolbox-test-{}", std::process::id()));
    let path = dir.join("toolbox.json");
    let _ = std::fs::remove_dir_all(&dir);

    let mut store = ToolboxStore::default();
    let n1 = store.add_note(
        "灵感".into(),
        "百宝袋工具箱第一条随手记".into(),
        NoteColor::Amber,
    );
    let n2 = store.add_note(String::new(), "自动截取首行作为标题".into(), NoteColor::Sky);
    store.notes.iter_mut().find(|n| n.id == n2).unwrap().pinned = true;
    store
        .add_anniversary(AnniversaryItem {
            title: "入职纪念".into(),
            date: "2024/05/20".into(),
            repeat_yearly: true,
            kind: AnniversaryKind::Life,
            ..Default::default()
        })
        .unwrap();
    store.save_to(&path).unwrap();

    let loaded = ToolboxStore::load_from(&path);
    assert_eq!(loaded.notes.len(), 2);
    assert_eq!(loaded.anniversaries.len(), 1);
    assert_eq!(loaded.anniversaries[0].date, "2024-05-20");
    let order = loaded.sorted_note_indices();
    assert_eq!(loaded.notes[order[0]].id, n2);
    assert_eq!(loaded.notes[order[1]].id, n1);
    assert_eq!(
        loaded.notes[order[0]].display_title(),
        "自动截取首行作为标题"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn salary_config_computes_phases_millisecond_precision_overtime_and_sanitizes() {
    use chrono::{DateTime, FixedOffset};

    let fixed = FixedOffset::east_opt(8 * 3600).unwrap();
    let make_dt = |h: u32, m: u32, s: u32, ms: u32| -> DateTime<Local> {
        let naive = NaiveDate::from_ymd_opt(2026, 11, 30)
            .unwrap()
            .and_hms_milli_opt(h, m, s, ms)
            .unwrap();
        DateTime::<Local>::from_naive_utc_and_offset(naive - fixed, fixed)
    };

    let mut cfg = SalaryConfig {
        monthly_salary: 18_000.0,
        work_days_per_month: 20.0,
        start_time: "09:00".into(),
        end_time: "18:00".into(),
        count_overtime: false,
        show_in_capsule: false,
    };
    // Daily = 900.0, work_duration = 9h = 32400s, hourly = 100.0, per_sec = 900 / 32400
    assert!((cfg.daily_salary() - 900.0).abs() < 1e-9);
    assert!((cfg.work_duration_secs() - 32_400.0).abs() < 1e-9);
    assert!((cfg.hourly_rate() - 100.0).abs() < 1e-9);
    let expected_per_sec = 900.0 / 32_400.0;
    assert!((cfg.per_second() - expected_per_sec).abs() < 1e-12);

    // 1. Before work (08:30:00 -> 1800s until 09:00)
    let before = cfg.compute_at(make_dt(8, 30, 0, 0));
    assert_eq!(before.phase, SalaryDayPhase::BeforeWork);
    assert_eq!(before.earned_today, 0.0);
    assert_eq!(before.progress, 0.0);
    assert_eq!(before.remaining_secs, 1800);

    // 2. Mid-workday with millisecond precision (13:30:00.500 -> 16200.5s elapsed)
    let mid = cfg.compute_at(make_dt(13, 30, 0, 500));
    assert_eq!(mid.phase, SalaryDayPhase::Working);
    assert!((mid.earned_today - 16_200.5 * expected_per_sec).abs() < 1e-9);
    assert!((mid.progress - (16_200.5_f64 / 32_400.0_f64) as f32).abs() < 1e-5);
    assert_eq!(mid.remaining_secs, 16_200);

    // 3. After work without overtime (19:00:00 -> capped at daily)
    let after_no_ot = cfg.compute_at(make_dt(19, 0, 0, 0));
    assert_eq!(after_no_ot.phase, SalaryDayPhase::AfterWork);
    assert!((after_no_ot.earned_today - 900.0).abs() < 1e-9);
    assert_eq!(after_no_ot.progress, 1.0);
    assert_eq!(after_no_ot.remaining_secs, 3600);

    // 4. After work with overtime (19:00:00 -> 10h * 100 = 1000.0)
    cfg.count_overtime = true;
    let after_ot = cfg.compute_at(make_dt(19, 0, 0, 0));
    assert_eq!(after_ot.phase, SalaryDayPhase::AfterWork);
    assert!((after_ot.earned_today - 1000.0).abs() < 1e-9);
    assert_eq!(after_ot.progress, 1.0);
    assert_eq!(after_ot.remaining_secs, 3600);

    // 5. Parse & sanitize invalid inputs + 24:00 & cross-midnight night shifts
    assert_eq!(SalaryConfig::parse_hhmm_secs("9:00"), Some(9 * 3600));
    assert_eq!(
        SalaryConfig::parse_hhmm_secs(" 18:30 "),
        Some(18 * 3600 + 30 * 60)
    );
    assert_eq!(SalaryConfig::parse_hhmm_secs("24:00"), Some(86_400));
    assert_eq!(SalaryConfig::parse_hhmm_secs("24:01"), None);
    assert_eq!(SalaryConfig::parse_hhmm_secs("09:60"), None);
    assert_eq!(SalaryConfig::parse_hhmm_secs("bad"), None);
    assert_eq!(SalaryConfig::format_hhmm(9 * 3600 + 5 * 60), "09:05");
    assert_eq!(SalaryConfig::format_hhmm(86_400), "24:00");

    let mut broken = SalaryConfig {
        monthly_salary: f64::NAN,
        work_days_per_month: 0.0,
        start_time: "09:00".into(),
        end_time: "09:05".into(),
        count_overtime: false,
        show_in_capsule: false,
    };
    broken.sanitize();
    assert_eq!(broken.monthly_salary, 10_000.0);
    assert_eq!(broken.work_days_per_month, 1.0);
    assert_eq!(broken.start_time, "09:00");
    assert_eq!(broken.end_time, "18:00");

    let mut compact = SalaryConfig {
        monthly_salary: 50.0,
        work_days_per_month: 40.0,
        start_time: "9:5".into(),
        end_time: "18:30".into(),
        count_overtime: true,
        show_in_capsule: false,
    };
    compact.sanitize();
    assert_eq!(compact.monthly_salary, 100.0);
    assert_eq!(compact.work_days_per_month, 31.0);
    assert_eq!(compact.start_time, "09:05");
    assert_eq!(compact.end_time, "18:30");

    // 6. Overnight shift (22:00 -> 06:00 = 8h) + 18:00 -> 24:00 (6h)
    let mut night = SalaryConfig {
        monthly_salary: 16_000.0,
        work_days_per_month: 20.0, // daily = 800, hourly = 100
        start_time: "22:00".into(),
        end_time: "06:00".into(),
        count_overtime: true,
        show_in_capsule: false,
    };
    night.sanitize();
    assert_eq!(night.start_time, "22:00");
    assert_eq!(night.end_time, "06:00");
    assert_eq!(night.work_duration_secs(), 8.0 * 3600.0);
    assert!((night.hourly_rate() - 100.0).abs() < 1e-9);

    let night_before = night.compute_at(make_dt(21, 0, 0, 0));
    assert_eq!(night_before.phase, SalaryDayPhase::BeforeWork);
    assert_eq!(night_before.remaining_secs, 3600);

    let night_pre_midnight = night.compute_at(make_dt(23, 0, 0, 0));
    assert_eq!(night_pre_midnight.phase, SalaryDayPhase::Working);
    assert!((night_pre_midnight.earned_today - 100.0).abs() < 1e-6);

    let night_post_midnight = night.compute_at(make_dt(2, 0, 0, 0));
    assert_eq!(night_post_midnight.phase, SalaryDayPhase::Working);
    assert!((night_post_midnight.earned_today - 400.0).abs() < 1e-6);
    assert!((night_post_midnight.progress - 0.5).abs() < 1e-5);
    assert_eq!(night_post_midnight.remaining_secs, 4 * 3600);

    let night_after = night.compute_at(make_dt(7, 0, 0, 0));
    assert_eq!(night_after.phase, SalaryDayPhase::AfterWork);
    assert!((night_after.earned_today - 900.0).abs() < 1e-6);

    // 7. Muyu audio 45ms throttle slot guard
    let slot = std::sync::atomic::AtomicU64::new(0);
    assert!(try_acquire_muyu_audio_slot_in(&slot, 0));
    assert!(!try_acquire_muyu_audio_slot_in(&slot, 20));
    assert!(!try_acquire_muyu_audio_slot_in(&slot, 44));
    assert!(try_acquire_muyu_audio_slot_in(&slot, 45));
}

#[test]
fn muyu_store_knocks_rolls_over_day_cycles_phrases_and_resets_today() {
    let day1 = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    let day2 = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let mut muyu = MuyuStore::default();
    assert_eq!(muyu.phrase(), "功德 +1");
    assert!(muyu.sound_enabled);
    assert_eq!(muyu.auto_interval_ms, 1000);

    assert_eq!(muyu.knock(day1), 1);
    assert_eq!(muyu.knock(day1), 2);
    assert_eq!(muyu.today_count, 2);
    assert_eq!(muyu.total_count, 2);
    assert_eq!(muyu.today_date, "2026-11-30");

    // Cross-day rollover resets today_count while preserving total_count
    muyu.sync_day(day2);
    assert_eq!(muyu.today_count, 0);
    assert_eq!(muyu.total_count, 2);
    assert_eq!(muyu.today_date, "2026-12-01");
    assert_eq!(muyu.knock(day2), 1);
    assert_eq!(muyu.total_count, 3);

    // Reset today keeps total_count intact
    muyu.reset_today(day2);
    assert_eq!(muyu.today_count, 0);
    assert_eq!(muyu.total_count, 3);

    // Phrase cycling wraps cleanly across all presets
    let mut seen = Vec::new();
    for _ in 0..MUYU_PHRASE_PRESETS.len() {
        seen.push(muyu.cycle_phrase());
    }
    assert_eq!(seen.len(), 6);
    assert_eq!(muyu.phrase(), "功德 +1");

    // Sanitize clamps out-of-range fields
    muyu.phrase_idx = 99;
    muyu.auto_interval_ms = 100;
    muyu.sanitize();
    assert_eq!(muyu.phrase_idx, 99 % MUYU_PHRASE_PRESETS.len());
    assert_eq!(muyu.auto_interval_ms, 350);
}

#[test]
fn muyu_wav_synth_produces_valid_riff_pcm_with_bounded_nonzero_samples() {
    let wav = build_muyu_knock_wav();
    assert!(wav.len() > 44);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(&wav[12..16], b"fmt ");
    assert_eq!(&wav[36..40], b"data");

    let riff_size = u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize;
    let audio_fmt = u16::from_le_bytes(wav[20..22].try_into().unwrap());
    let channels = u16::from_le_bytes(wav[22..24].try_into().unwrap());
    let sample_rate = u32::from_le_bytes(wav[24..28].try_into().unwrap());
    let bits_per_sample = u16::from_le_bytes(wav[34..36].try_into().unwrap());
    let data_size = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;

    assert_eq!(riff_size, wav.len() - 8);
    assert_eq!(audio_fmt, 1);
    assert_eq!(channels, 1);
    assert_eq!(sample_rate, 44_100);
    assert_eq!(bits_per_sample, 16);
    assert_eq!(data_size, wav.len() - 44);
    assert_eq!(data_size % 2, 0);

    let mut max_abs: i32 = 0;
    let (chunks, _) = wav[44..].as_chunks::<2>();
    for &[lo, hi] in chunks {
        let s = i16::from_le_bytes([lo, hi]);
        max_abs = max_abs.max(i32::from(s).abs());
    }
    assert!(
        max_abs > 5_000,
        "synthesized knock should have audible peak, got {max_abs}"
    );
    assert!(max_abs <= i32::from(i16::MAX));
}

#[test]
fn toolbox_store_backward_compatible_with_legacy_json_and_persists_salary_and_muyu() {
    // Legacy JSON missing salary and muyu fields must load with clean defaults
    let legacy_json = r#"{"notes":[],"anniversaries":[]}"#;
    let mut parsed: ToolboxStore = serde_json::from_str(legacy_json).unwrap();
    parsed.sanitize();
    assert_eq!(parsed.salary, SalaryConfig::default());
    assert_eq!(parsed.muyu, MuyuStore::default());

    // Roundtrip with custom salary & muyu
    let dir = std::env::temp_dir().join(format!(
        "pawkit-toolbox-salary-muyu-test-{}",
        std::process::id()
    ));
    let path = dir.join("toolbox.json");
    let _ = std::fs::remove_dir_all(&dir);

    parsed.salary = SalaryConfig {
        monthly_salary: 25_000.0,
        work_days_per_month: 22.0,
        start_time: "9:30".into(),
        end_time: "18:30".into(),
        count_overtime: true,
        show_in_capsule: true,
    };
    let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    parsed.muyu.knock(today);
    parsed.muyu.cycle_phrase();
    parsed.muyu.auto_interval_ms = 600;
    parsed.muyu.show_in_capsule = true;
    parsed.stopwatch_show_in_capsule = true;
    parsed.anniversary_show_in_capsule = true;
    parsed.save_to(&path).unwrap();

    let loaded = ToolboxStore::load_from(&path);
    assert_eq!(loaded.salary.monthly_salary, 25_000.0);
    assert_eq!(loaded.salary.start_time, "09:30");
    assert_eq!(loaded.salary.end_time, "18:30");
    assert!(loaded.salary.count_overtime);
    assert!(loaded.salary.show_in_capsule);
    assert_eq!(loaded.muyu.today_count, 1);
    assert_eq!(loaded.muyu.total_count, 1);
    assert_eq!(loaded.muyu.phrase(), "Bug -1");
    assert_eq!(loaded.muyu.auto_interval_ms, 600);
    assert!(loaded.muyu.show_in_capsule);
    assert!(loaded.stopwatch_show_in_capsule);
    assert!(loaded.anniversary_show_in_capsule);

    assert!(ToolboxTool::Salary.plugin_meta().has_capsule);
    assert!(ToolboxTool::Stopwatch.plugin_meta().has_capsule);
    assert!(ToolboxTool::Muyu.plugin_meta().has_capsule);
    assert!(ToolboxTool::Anniversary.plugin_meta().has_capsule);
    assert!(!ToolboxTool::Volume.plugin_meta().has_capsule);
    assert!(!ToolboxTool::Notes.plugin_meta().has_capsule);

    // Verify ToolboxTool enum registrations & TOOL_SPECS alignment
    assert_eq!(ToolboxTool::ALL.len(), 8);
    assert_eq!(
        ToolboxTool::from_plugin_id("toolbox-screenshot"),
        Some(ToolboxTool::Screenshot)
    );
    assert_eq!(
        ToolboxTool::from_plugin_id("toolbox-window-pin"),
        Some(ToolboxTool::WindowPin)
    );
    assert!(ToolboxTool::WindowPin.plugin_meta().has_capsule);
    assert!(ToolboxTool::WindowPin.plugin_meta().has_settings);
    assert_eq!(
        ToolboxTool::from_plugin_id("toolbox-salary"),
        Some(ToolboxTool::Salary)
    );
    assert_eq!(
        ToolboxTool::from_plugin_id("toolbox-muyu"),
        Some(ToolboxTool::Muyu)
    );
    assert_eq!(ToolboxTool::Salary.label(), "每秒收入");
    assert_eq!(ToolboxTool::Salary.full_name(), "实时每秒收入");
    assert_eq!(ToolboxTool::Muyu.label(), "敲木鱼");
    assert_eq!(ToolboxTool::Muyu.full_name(), "电子敲木鱼");
    for (idx, tool) in ToolboxTool::ALL.into_iter().enumerate() {
        assert_eq!(TOOL_SPECS[idx].tool, tool);
        assert_eq!(ToolboxTool::from_plugin_id(tool.plugin_id()), Some(tool));
        assert_eq!(tool.has_capsule(), tool.plugin_meta().has_capsule);
        assert_eq!(tool.has_settings(), tool.plugin_meta().has_settings);
    }

    let _ = std::fs::remove_dir_all(&dir);
}
