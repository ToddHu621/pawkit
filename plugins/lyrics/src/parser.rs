use crate::model::{LyricLine, LyricWord, LyricsDoc, MAX_TEXT};
use regex::Regex;
use std::sync::OnceLock;

const MAX_LINES: usize = 5000;
const MAX_LINE_TEXT: usize = 8192;

fn parse_time(tag: &str) -> Option<f32> {
    let mut parts = tag.split(':');
    let m: u32 = parts.next()?.trim().parse().ok()?;
    let rest = parts.next()?.trim();
    let seconds = match parts.next() {
        Some(fraction) => format!("{rest}.{fraction}"),
        None => rest.replace(',', "."),
    };
    if parts.next().is_some() {
        return None;
    }
    let s: f32 = seconds.parse().ok()?;
    if !s.is_finite() || !(0.0..60.0).contains(&s) {
        return None;
    }
    Some(m as f32 * 60.0 + s)
}

fn parse_lrc_offset_tag(tag: &str) -> Option<f32> {
    let rest = tag.strip_prefix("offset:").or_else(|| tag.strip_prefix("OFFSET:"))?;
    let ms: i32 = rest.trim().parse().ok()?;
    Some(ms as f32 / 1000.0)
}

fn is_metadata_tag(tag: &str) -> bool {
    let lower = tag.trim().to_ascii_lowercase();
    ["ti:", "ar:", "al:", "by:", "offset:", "re:", "ve:"]
        .iter()
        .any(|p| lower.starts_with(p))
}

fn is_instrumental_text(lines: &[LyricLine]) -> bool {
    let non_empty: Vec<&str> = lines
        .iter()
        .map(|l| l.text.trim())
        .filter(|t| !t.is_empty() && !is_credit(t))
        .collect();
    if non_empty.is_empty() || non_empty.len() > 2 {
        return false;
    }
    non_empty.iter().all(|t| {
        let low = t.to_ascii_lowercase();
        t.contains("纯音乐")
            || t.contains("无人声")
            || low.contains("instrumental")
            || low == "music"
    })
}

fn remap_words_to_trimmed(
    untrimmed: &str,
    raw_spans: Vec<(f32, f32, usize, usize)>,
) -> (String, Vec<LyricWord>) {
    let trimmed = untrimmed.trim().to_string();
    let trimmed_chars = trimmed.chars().count();
    if trimmed_chars == 0 || raw_spans.is_empty() {
        return (trimmed, Vec::new());
    }
    let lead_ws = untrimmed.chars().take_while(|c| c.is_whitespace()).count();
    let mut words = Vec::with_capacity(raw_spans.len());
    for (start_secs, duration_secs, cs, ce) in raw_spans {
        let new_cs = cs.saturating_sub(lead_ws).min(trimmed_chars);
        let new_ce = ce.saturating_sub(lead_ws).min(trimmed_chars);
        if new_ce > new_cs && start_secs.is_finite() {
            words.push(LyricWord {
                start_secs: start_secs.max(0.0),
                duration_secs: if duration_secs.is_finite() && duration_secs > 0.0 {
                    duration_secs
                } else {
                    0.0
                },
                char_start: new_cs,
                char_end: new_ce,
            });
        }
    }
    (trimmed, words)
}

fn parse_enhanced_lrc_body(
    body_raw: &str,
    line_start_secs: f32,
) -> (String, Vec<LyricWord>, Option<f32>) {
    static WORD_TIMED_TAG: OnceLock<Regex> = OnceLock::new();
    let word_tag = WORD_TIMED_TAG
        .get_or_init(|| Regex::new(r"<(\d{1,3}:\d{2}(?:[.,:]\d{1,3})?)>").unwrap());
    let tags: Vec<(usize, usize, f32)> = word_tag
        .captures_iter(body_raw)
        .filter_map(|cap| {
            let full = cap.get(0)?;
            let t = parse_time(&cap[1])?;
            Some((full.start(), full.end(), t))
        })
        .collect();
    if tags.is_empty() {
        return (body_raw.trim().to_string(), Vec::new(), None);
    }

    let mut untrimmed = String::with_capacity(body_raw.len());
    let mut raw_spans: Vec<(f32, f32, usize, usize)> = Vec::with_capacity(tags.len() + 1);
    let mut char_pos = 0usize;
    let mut explicit_end: Option<f32> = None;

    let prefix = &body_raw[..tags[0].0];
    if !prefix.is_empty() {
        let count = prefix.chars().count();
        let dur = (tags[0].2 - line_start_secs).max(0.0);
        raw_spans.push((line_start_secs, dur, char_pos, char_pos + count));
        untrimmed.push_str(prefix);
        char_pos += count;
    }

    for (i, &(_, be, t_i)) in tags.iter().enumerate() {
        let next_bs = tags.get(i + 1).map_or(body_raw.len(), |m| m.0);
        let piece = &body_raw[be..next_bs];
        if piece.is_empty() {
            if i + 1 == tags.len() {
                explicit_end = Some(t_i);
            }
            continue;
        }
        let count = piece.chars().count();
        let dur = tags
            .get(i + 1)
            .map_or(0.0, |next| (next.2 - t_i).max(0.0));
        raw_spans.push((t_i, dur, char_pos, char_pos + count));
        untrimmed.push_str(piece);
        char_pos += count;
    }

    let (trimmed, words) = remap_words_to_trimmed(&untrimmed, raw_spans);
    (trimmed, words, explicit_end)
}

fn parse_ms_word_tags(rest: &str, line_start_ms: u32, line_dur_ms: u32) -> (String, Vec<LyricWord>) {
    static MS_WORD: OnceLock<Regex> = OnceLock::new();
    let word_re = MS_WORD.get_or_init(|| {
        Regex::new(r"(?:<(\d+),(\d+)(?:,\d+)?>|\((\d+),(\d+)(?:,\d+)?\))").unwrap()
    });
    let matches: Vec<(usize, usize, u32, u32, bool)> = word_re
        .captures_iter(rest)
        .filter_map(|cap| {
            let full = cap.get(0)?;
            if let (Some(a), Some(b)) = (cap.get(1), cap.get(2)) {
                Some((full.start(), full.end(), a.as_str().parse().ok()?, b.as_str().parse().ok()?, true))
            } else {
                Some((
                    full.start(),
                    full.end(),
                    cap.get(3)?.as_str().parse().ok()?,
                    cap.get(4)?.as_str().parse().ok()?,
                    false,
                ))
            }
        })
        .collect();
    if matches.is_empty() {
        return (rest.trim().to_string(), Vec::new());
    }

    let prefix = &rest[..matches[0].0];
    let suffix = &rest[matches.last().unwrap().1..];
    let tag_after_word = !prefix.trim().is_empty() && suffix.trim().is_empty();
    let all_angle = matches.iter().all(|m| m.4);
    let relative_offset = all_angle
        && line_start_ms > 500
        && matches[0].2.saturating_add(500) < line_start_ms
        && matches
            .iter()
            .all(|m| m.2 <= line_dur_ms.saturating_add(1000));

    let to_start_secs = |raw_ms: u32| -> f32 {
        let abs_ms = if relative_offset {
            line_start_ms.saturating_add(raw_ms)
        } else {
            raw_ms
        };
        abs_ms as f32 / 1000.0
    };

    let mut untrimmed = String::with_capacity(rest.len());
    let mut raw_spans: Vec<(f32, f32, usize, usize)> = Vec::with_capacity(matches.len());
    let mut char_pos = 0usize;

    if tag_after_word {
        let mut prev_end = 0usize;
        for &(bs, be, ws, wd, _) in &matches {
            let piece = &rest[prev_end..bs];
            prev_end = be;
            let count = piece.chars().count();
            if count > 0 {
                raw_spans.push((
                    to_start_secs(ws),
                    wd as f32 / 1000.0,
                    char_pos,
                    char_pos + count,
                ));
                untrimmed.push_str(piece);
                char_pos += count;
            }
        }
        untrimmed.push_str(&rest[prev_end..]);
    } else {
        if !prefix.is_empty() {
            untrimmed.push_str(prefix);
            char_pos += prefix.chars().count();
        }
        for (i, &(_, be, ws, wd, _)) in matches.iter().enumerate() {
            let next_bs = matches.get(i + 1).map_or(rest.len(), |m| m.0);
            let piece = &rest[be..next_bs];
            let count = piece.chars().count();
            if count > 0 {
                raw_spans.push((
                    to_start_secs(ws),
                    wd as f32 / 1000.0,
                    char_pos,
                    char_pos + count,
                ));
                untrimmed.push_str(piece);
                char_pos += count;
            }
        }
    }

    remap_words_to_trimmed(&untrimmed, raw_spans)
}

fn parse_krc_word_tags(rest: &str, line_start_ms: u32) -> (String, Vec<LyricWord>) {
    static WORD_TAG: OnceLock<Regex> = OnceLock::new();
    let word_tag = WORD_TAG.get_or_init(|| Regex::new(r"<(\d+),(\d+),\d+>").unwrap());
    let matches: Vec<(usize, usize, u32, u32)> = word_tag
        .captures_iter(rest)
        .filter_map(|cap| {
            let full = cap.get(0)?;
            Some((
                full.start(),
                full.end(),
                cap[1].parse::<u32>().ok()?,
                cap[2].parse::<u32>().ok()?,
            ))
        })
        .collect();
    if matches.is_empty() {
        return (rest.trim().to_string(), Vec::new());
    }

    let mut untrimmed = String::with_capacity(rest.len());
    let mut raw_spans: Vec<(f32, f32, usize, usize)> = Vec::with_capacity(matches.len());
    let mut char_pos = 0usize;

    let prefix = &rest[..matches[0].0];
    if !prefix.is_empty() {
        untrimmed.push_str(prefix);
        char_pos += prefix.chars().count();
    }
    for (i, &(_, be, off_ms, dur_ms)) in matches.iter().enumerate() {
        let next_bs = matches.get(i + 1).map_or(rest.len(), |m| m.0);
        let piece = &rest[be..next_bs];
        let count = piece.chars().count();
        if count > 0 {
            let start_secs = line_start_ms.saturating_add(off_ms) as f32 / 1000.0;
            let duration_secs = dur_ms as f32 / 1000.0;
            raw_spans.push((start_secs, duration_secs, char_pos, char_pos + count));
            untrimmed.push_str(piece);
            char_pos += count;
        }
    }

    remap_words_to_trimmed(&untrimmed, raw_spans)
}

struct ParsedLrcEntry {
    line: LyricLine,
    words: Vec<LyricWord>,
    explicit_end_secs: Option<f32>,
}

/// 解析标准 LRC 文本；支持多时间戳复用、行内方括号保留、`[offset:ms]`、逐字 `<mm:ss.xx>` 标签及同时间戳双语译文合并。
pub fn parse_lrc(raw: &str) -> LyricsDoc {
    if raw.len() > MAX_TEXT {
        return LyricsDoc::default();
    }
    let mut raw_lines: Vec<(f32, String, Vec<LyricWord>, Option<f32>)> = Vec::new();
    let mut copied = 0usize;
    let mut tag_offset_secs = 0.0f32;

    for line in raw.lines() {
        let mut times = Vec::new();
        let mut text = line.trim_start_matches('\u{feff}');
        while text.starts_with('[') {
            let Some(end_rel) = text.find(']') else {
                break;
            };
            let tag = &text[1..end_rel];
            if let Some(t) = parse_time(tag) {
                times.push(t);
            } else if let Some(off) = parse_lrc_offset_tag(tag) {
                tag_offset_secs = off;
            } else if times.is_empty() && is_metadata_tag(tag) {
                text = &text[end_rel + 1..];
                continue;
            } else {
                break;
            }
            text = &text[end_rel + 1..];
        }
        let body_raw = text.trim();
        let first_t = times.first().copied().unwrap_or(0.0);
        let (body, base_words, base_explicit_end) = parse_enhanced_lrc_body(body_raw, first_t);
        copied = copied.saturating_add(body.len().saturating_mul(times.len()));
        if body.len() > MAX_LINE_TEXT || copied > 2 * MAX_TEXT || raw_lines.len() + times.len() > MAX_LINES {
            return LyricsDoc::default();
        }
        if body.is_empty() && times.is_empty() {
            continue;
        }
        for t in times {
            let adj = (t + tag_offset_secs).max(0.0);
            let delta = (t - first_t) + tag_offset_secs;
            let shifted_words: Vec<LyricWord> = base_words
                .iter()
                .map(|w| LyricWord {
                    start_secs: (w.start_secs + delta).max(0.0),
                    duration_secs: w.duration_secs,
                    char_start: w.char_start,
                    char_end: w.char_end,
                })
                .collect();
            let shifted_end = base_explicit_end.map(|e| (e + delta).max(0.0));
            raw_lines.push((adj, body.clone(), shifted_words, shifted_end));
        }
    }

    raw_lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    // 合并同时间戳的双语译文行（第一条为原文，紧随同时间戳的非空行合并为 translation）
    let mut merged: Vec<ParsedLrcEntry> = Vec::with_capacity(raw_lines.len());
    for (t, text, words, explicit_end_secs) in raw_lines {
        if let Some(last) = merged.last_mut() {
            if (last.line.time_secs - t).abs() < 0.01
                && !last.line.text.is_empty()
                && !text.is_empty()
                && last.line.translation.is_none()
                && last.line.text != text
            {
                last.line.translation = Some(text);
                continue;
            }
        }
        merged.push(ParsedLrcEntry {
            line: LyricLine {
                time_secs: t,
                text,
                translation: None,
            },
            words,
            explicit_end_secs,
        });
    }

    // 若存在正经演唱歌词行，剥离首部空白占位与首尾演职员/乐队署名行，确保前奏期间干净显示「前奏」
    let has_real_sung = merged
        .iter()
        .any(|e| !e.line.text.trim().is_empty() && !is_credit(&e.line.text));
    if has_real_sung {
        while merged
            .first()
            .is_some_and(|e| e.line.text.trim().is_empty() || is_credit(&e.line.text))
        {
            merged.remove(0);
        }
        while merged
            .last()
            .is_some_and(|e| !e.line.text.trim().is_empty() && is_credit(&e.line.text))
        {
            merged.pop();
        }
    }

    // 剔除与下一句间隔不足 4.5s 的空白占位时间戳行，避免换气瞬间闪空
    let mut entries: Vec<ParsedLrcEntry> = Vec::with_capacity(merged.len());
    let mut next_sung_t: Option<f32> = None;
    for entry in merged.into_iter().rev() {
        let blank = entry.line.text.trim().is_empty();
        if blank {
            if let Some(nt) = next_sung_t {
                if nt - entry.line.time_secs < 4.5 {
                    continue;
                }
            }
        } else {
            next_sung_t = Some(entry.line.time_secs);
        }
        entries.push(entry);
    }
    entries.reverse();

    // 补全每句最后一个逐字项的持续时长（优先用显式尾时间戳，其次用下一句起始时间）
    for i in 0..entries.len() {
        let next_line_time = entries
            .get(i + 1..)
            .and_then(|rest| rest.iter().find(|n| n.line.time_secs > entries[i].line.time_secs))
            .map(|n| n.line.time_secs);
        let explicit_end = entries[i].explicit_end_secs;
        if let Some(last_word) = entries[i].words.last_mut() {
            if last_word.duration_secs <= 0.0 {
                let end = explicit_end
                    .filter(|&e| e > last_word.start_secs)
                    .or_else(|| next_line_time.filter(|&nt| nt > last_word.start_secs));
                if let Some(end) = end {
                    last_word.duration_secs = (end - last_word.start_secs).max(0.0);
                }
            }
        }
    }

    let has_any_words = entries.iter().any(|e| !e.words.is_empty());
    let mut lines = Vec::with_capacity(entries.len());
    let mut line_words = if has_any_words {
        Vec::with_capacity(entries.len())
    } else {
        Vec::new()
    };
    for entry in entries {
        lines.push(entry.line);
        if has_any_words {
            line_words.push(entry.words);
        }
    }

    let synced = !lines.is_empty() && lines.iter().any(|l| !l.text.is_empty());
    let instrumental = is_instrumental_text(&lines);
    LyricsDoc {
        lines,
        line_words,
        synced,
        instrumental,
        source_label: "LRC".into(),
    }
}

/// 解析纯文本无时间轴歌词（不伪造时间戳）。
pub fn parse_plain(raw: &str) -> LyricsDoc {
    if raw.len() > MAX_TEXT || raw.lines().count() > MAX_LINES {
        return LyricsDoc::default();
    }
    let mut lines = Vec::new();
    for l in raw.lines() {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        if t.len() > MAX_LINE_TEXT {
            return LyricsDoc::default();
        }
        lines.push(LyricLine {
            time_secs: 0.0,
            text: t.to_string(),
            translation: None,
        });
    }
    let instrumental = is_instrumental_text(&lines);
    LyricsDoc {
        lines,
        line_words: Vec::new(),
        synced: false,
        instrumental,
        source_label: "纯文本".into(),
    }
}

pub(crate) fn attach_translation(base: &mut LyricsDoc, trans_raw: &str) {
    let mut trans = parse_lrc(trans_raw);
    if !trans.synced {
        if let Some(ms_trans) = parse_ms_timed_lines(trans_raw) {
            trans = ms_trans;
        }
    }
    if !trans.synced || trans.lines.is_empty() {
        return;
    }
    for line in &mut base.lines {
        if line.text.trim().is_empty() || line.translation.is_some() {
            continue;
        }
        if let Some(matched) = trans
            .lines
            .iter()
            .find(|tl| (tl.time_secs - line.time_secs).abs() <= 0.35 && !tl.text.trim().is_empty())
        {
            if matched.text.trim() != line.text.trim() {
                line.translation = Some(matched.text.clone());
            }
        }
    }
}

pub(crate) fn is_credit(text: &str) -> bool {
    static CREDIT: OnceLock<Regex> = OnceLock::new();
    CREDIT
        .get_or_init(|| {
            const ROLE: &str = r"(?:作词|作曲|词曲|编曲|改编编曲|原曲编曲|现场编曲|联合编曲|编曲设计|词曲改编|改编词|改编曲|中文词|译词|谱曲|词|曲|演唱(?:者)?|原唱(?:者)?|主唱|伴唱|配唱(?:制作人)?|和声(?:编写|设计)?|和音(?:编写|设计)?|合音|合唱(?:团)?|总?监制|执行监制|出品(?:人|方)?|发行(?:方|公司)?|(?:音乐|联合|人声|现场)?制作(?:人|总监|统筹)?|(?:音乐|音响|舞台|视觉|艺术|乐队)总监|(?:音乐|声音|音响|舞台|视觉|封面)设计|(?:音乐|乐队|制作|项目|宣传|舞台|艺人|企划)?统筹|企划|乐队(?:队长)?|现场乐队|键盘(?:\s*[1-9一二三])?|钢琴|合成器|(?:木|电|古典|主音|节奏)?吉他(?:\s*[1-9一二三])?|吉他编写|贝斯|低音提琴|架子鼓|鼓手?|打击乐|弦乐(?:编写|监制|团)?|(?:第一|第二)?小提琴|中提琴|大提琴|铜管|管乐|萨克斯|小号|长号|长笛|单簧管|双簧管|圆号|竖琴|口琴|手风琴|古筝|琵琶|二胡|竹?笛|笛子|箫|唢呐|电脑编程|编程|(?:现场|音乐|后期)?混音(?:师|工程师)?|母带(?:工程师|后期处理|后期|处理)?|(?:人声|音频)?编辑|录音(?:师|工程师|棚|室)?|(?:现场)?调音(?:师)?|音响工程(?:师)?|监听(?:调音)?(?:师)?|修音|版权(?:方|提供)?|(?:特别)?鸣谢|文案|推广|营销|(?i:OP|SP|PGM|Program(?:ming)?|A&R|FOH|Lyrics?|Lyricist|Composer|Arranger|Producer|Mix(?:ing)?(?:\s*Engineer)?|Master(?:ing)?(?:\s*Engineer)?|Record(?:ing)?(?:\s*Engineer)?|Music\s*Director))";
            Regex::new(&format!(r"^\s*{ROLE}(?:\s*[/／&、]\s*{ROLE})*\s*[:：]")).unwrap()
        })
        .is_match(text)
}

pub(crate) fn parse_ms_timed_lines(raw: &str) -> Option<LyricsDoc> {
    if raw.len() > MAX_TEXT || raw.lines().count() > MAX_LINES {
        return None;
    }
    static MS_LINE: OnceLock<Regex> = OnceLock::new();
    let line_re = MS_LINE.get_or_init(|| Regex::new(r"^\[(\d+),(\d+)\]").unwrap());
    let mut parsed: Vec<(u32, u32, String, Vec<LyricWord>)> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        let Some(c) = line_re.captures(trimmed) else {
            continue;
        };
        let (Ok(start_ms), Ok(dur_ms)) = (c[1].parse::<u32>(), c[2].parse::<u32>()) else {
            continue;
        };
        if start_ms > 86_400_000 {
            continue;
        }
        let rest = &trimmed[c.get(0).unwrap().end()..];
        let (body, words) = parse_ms_word_tags(rest, start_ms, dur_ms);
        if body.len() > MAX_LINE_TEXT {
            return None;
        }
        parsed.push((start_ms, start_ms.saturating_add(dur_ms), body, words));
    }
    if parsed.is_empty() {
        return None;
    }
    parsed.sort_by_key(|(s, _, _, _)| *s);
    let has_sung = parsed
        .iter()
        .any(|(_, _, t, _)| !t.trim().is_empty() && !is_credit(t));
    if !has_sung {
        return None;
    }
    while parsed
        .first()
        .is_some_and(|(_, _, t, _)| t.trim().is_empty() || is_credit(t))
    {
        parsed.remove(0);
    }
    while parsed
        .last()
        .is_some_and(|(_, _, t, _)| !t.trim().is_empty() && is_credit(t))
    {
        parsed.pop();
    }
    let has_any_words = parsed.iter().any(|(_, _, _, w)| !w.is_empty());
    let mut lines = Vec::with_capacity(parsed.len());
    let mut line_words = if has_any_words {
        Vec::with_capacity(parsed.len())
    } else {
        Vec::new()
    };
    for (i, (start_ms, end_ms, text, words)) in parsed.iter().enumerate() {
        lines.push(LyricLine {
            time_secs: *start_ms as f32 / 1000.0,
            text: text.clone(),
            translation: None,
        });
        if has_any_words {
            line_words.push(words.clone());
        }
        if end_ms > start_ms
            && parsed
                .get(i + 1)
                .is_none_or(|next| next.0.saturating_sub(*end_ms) >= 4500)
        {
            lines.push(LyricLine {
                time_secs: *end_ms as f32 / 1000.0,
                text: String::new(),
                translation: None,
            });
            if has_any_words {
                line_words.push(Vec::new());
            }
        }
    }
    let instrumental = is_instrumental_text(&lines);
    Some(LyricsDoc {
        lines,
        line_words,
        synced: true,
        instrumental,
        source_label: "LRC".into(),
    })
}

pub(crate) fn lyrics_from_text(raw: &str) -> LyricsDoc {
    let lyrics = parse_lrc(raw);
    let body_timed = lyrics
        .lines
        .iter()
        .any(|line| !line.text.trim().is_empty() && !is_credit(&line.text));
    if lyrics.synced && body_timed {
        return lyrics;
    }
    if let Some(ms_doc) = parse_ms_timed_lines(raw) {
        return ms_doc;
    }
    let text = raw
        .lines()
        .filter(|line| !line.trim_start().starts_with("{\"t\""))
        .map(|line| {
            let mut rest = line.trim_start();
            while rest.starts_with('[') {
                match rest.find(']') {
                    Some(end) if parse_time(&rest[1..end]).is_some() => rest = &rest[end + 1..],
                    _ => break,
                }
            }
            rest
        })
        .collect::<Vec<_>>()
        .join("\n");
    parse_plain(&text)
}

pub(crate) fn parse_krc(raw: &str) -> LyricsDoc {
    if raw.len() > MAX_TEXT || raw.lines().count() > MAX_LINES / 2 {
        return LyricsDoc::default();
    }
    static LINE_TAG: OnceLock<Regex> = OnceLock::new();
    let line_tag = LINE_TAG.get_or_init(|| Regex::new(r"^\[(\d+),(\d+)\]").unwrap());
    let mut timed: Vec<(u32, u32, String, Vec<LyricWord>)> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_start_matches('\u{feff}');
        let Some(c) = line_tag.captures(trimmed) else {
            continue;
        };
        let (Ok(start), Ok(length)) = (c[1].parse::<u32>(), c[2].parse::<u32>()) else {
            continue;
        };
        let Some(end) = start.checked_add(length).filter(|end| *end <= 86_400_000) else {
            continue;
        };
        let (text, words) = parse_krc_word_tags(&trimmed[c.get(0).unwrap().end()..], start);
        if text.len() > MAX_LINE_TEXT {
            return LyricsDoc::default();
        }
        timed.push((start, end, text, words));
    }
    if timed.is_empty() {
        return parse_lrc(raw);
    }
    timed.sort_by_key(|line| line.0);
    let has_any_words = timed.iter().any(|(_, _, _, w)| !w.is_empty());
    let mut lines = Vec::with_capacity(timed.len());
    let mut line_words = if has_any_words {
        Vec::with_capacity(timed.len())
    } else {
        Vec::new()
    };
    for (i, (start, end, text, words)) in timed.iter().enumerate() {
        lines.push(LyricLine {
            time_secs: *start as f32 / 1000.0,
            text: text.clone(),
            translation: None,
        });
        if has_any_words {
            line_words.push(words.clone());
        }
        if end > start && timed.get(i + 1).is_none_or(|next| next.0.saturating_sub(*end) >= 3000) {
            lines.push(LyricLine {
                time_secs: *end as f32 / 1000.0,
                text: String::new(),
                translation: None,
            });
            if has_any_words {
                line_words.push(Vec::new());
            }
        }
    }
    let synced = lines.iter().any(|l| !l.text.is_empty());
    let instrumental = is_instrumental_text(&lines);
    LyricsDoc {
        lines,
        line_words,
        synced,
        instrumental,
        source_label: "酷狗本地".into(),
    }
}
