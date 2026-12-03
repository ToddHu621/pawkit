use crate::model::LyricsDoc;
use crate::parser::is_credit;
use regex::Regex;
use std::sync::OnceLock;

fn is_native_script(c: char) -> bool {
    matches!(
        c,
        '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{3040}'..='\u{30FF}'
    )
}

pub(crate) fn romanized(track: &str, lyrics: &LyricsDoc) -> bool {
    if !track.chars().any(is_native_script) {
        return false;
    }
    let (mut native, mut latin) = (0usize, 0usize);
    for line in lyrics.lines.iter().filter(|l| !is_credit(&l.text)) {
        for c in line.text.chars() {
            if is_native_script(c) {
                native += 1;
            } else if c.is_ascii_alphabetic() {
                latin += 1;
            }
        }
    }
    latin >= 40 && native * 20 < native + latin
}

pub(crate) fn normalized(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn artist_set(artist: &str) -> Vec<String> {
    let mut parts: Vec<String> = artist
        .split(['/', '、', ',', '，', '&', ';', '；'])
        .map(normalized)
        .filter(|s| !s.is_empty())
        .collect();
    parts.sort();
    parts.dedup();
    parts
}

fn clean_title(track: &str) -> String {
    static NOISE_TAGS: OnceLock<Regex> = OnceLock::new();
    static TRAILING_PACKAGING: OnceLock<Regex> = OnceLock::new();
    let noise = NOISE_TAGS.get_or_init(|| {
        Regex::new(
            r"(?i)\s*[\(\[（【]\s*(?:official(?:\s+music|\s+lyric)?\s*(?:video|audio|mv)|lyrics?|lyric\s+video|visualizer|audio|mv|explicit|clean|hi-?res|sq|hq|(?:(?:\d{4}\s+)?remaster(?:ed)?(?:\s+\d{4})?)|album\s+version|single\s+version)\s*[\)\]）】]",
        )
        .unwrap()
    });
    let packaging = TRAILING_PACKAGING
        .get_or_init(|| Regex::new(r"(?i)\s+[-–—]\s*(?:single|ep|remaster(?:ed)?(?:\s+\d{4})?)\s*$").unwrap());
    let s1 = noise.replace_all(track, "");
    let s2 = packaging.replace_all(&s1, "");
    s2.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn strip_edition_and_live_tags(track: &str) -> String {
    static EDITION: OnceLock<Regex> = OnceLock::new();
    static TAIL_LIVE: OnceLock<Regex> = OnceLock::new();
    let edition = EDITION.get_or_init(|| {
        Regex::new(
            r"(?i)\s*[\(\[（【]\s*(?:live[^()（）\[\]【】]*|现场[^()（）\[\]【】]*|演唱会[^()（）\[\]【】]*|影视[^()（）\[\]【】]*|电影[^()（）\[\]【】]*|电视剧[^()（）\[\]【】]*|ost|原声[^()（）\[\]【】]*|\d{4}版|新版|正式版)\s*[\)\]）】]",
        )
        .unwrap()
    });
    let tail_live = TAIL_LIVE
        .get_or_init(|| Regex::new(r"(?i)\s+[-–—]\s*(?:live(?:\s+version)?|现场版)\s*$").unwrap());
    let cleaned = clean_title(track);
    let (without_feat, _) = split_feature(&cleaned);
    let s1 = edition.replace_all(&without_feat, "");
    let s2 = tail_live.replace_all(&s1, "");
    s2.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn special_version_flags(title: &str) -> (bool, bool) {
    let low = title.to_lowercase();
    let is_inst = low.contains("伴奏")
        || low.contains("instrumental")
        || low.contains("off vocal")
        || low.contains("karaoke")
        || low.contains("无人声");
    let is_remix = low.contains("remix")
        || low.contains("dj版")
        || low.contains("(dj")
        || low.contains("（dj")
        || low.contains("bootleg")
        || low.contains("mashup")
        || low.contains("慢摇")
        || low.contains("串烧");
    (is_inst, is_remix)
}

fn split_feature(text: &str) -> (String, String) {
    static BRACKET_FEAT: OnceLock<Regex> = OnceLock::new();
    static TAIL_FEAT: OnceLock<Regex> = OnceLock::new();
    let bracket_pat = BRACKET_FEAT.get_or_init(|| {
        Regex::new(r"(?i)[\(\[（【]\s*(?:feat(?:uring)?|ft)\.?\s+([^()（）\[\]【】]+)\s*[\)\]）】]")
            .unwrap()
    });
    let tail_pat = TAIL_FEAT.get_or_init(|| {
        Regex::new(r"(?i)\b(?:feat(?:uring)?|ft)(?:\.\s*|\s+)([^()（）\[\]【】]+)[)）\]】]?\s*$")
            .unwrap()
    });

    let mut guests = Vec::new();
    let mut working = bracket_pat
        .replace_all(text, |caps: &regex::Captures<'_>| {
            guests.push(caps[1].trim().to_string());
            ""
        })
        .into_owned();
    if let Some(c) = tail_pat.captures(&working) {
        guests.push(c[1].trim().to_string());
        let start = c.get(0).unwrap().start();
        working = working[..start]
            .trim_end_matches([' ', '(', '（', '[', '【'])
            .to_string();
    }
    let clean_main = working.split_whitespace().collect::<Vec<_>>().join(" ");
    (clean_main, guests.join("/"))
}

pub(crate) fn song_identity(title: &str, artist: &str) -> (String, Vec<String>) {
    let cleaned = clean_title(title);
    let (title_main, guests) = split_feature(&cleaned);
    let (lead, featured) = split_feature(artist);
    let artists = if artist.trim().is_empty() {
        Vec::new()
    } else {
        artist_set(&format!("{lead}/{featured}/{guests}"))
    };
    (normalized(&title_main), artists)
}

fn same_song(title: &str, artist: &str, other_title: &str, other_artist: &str) -> bool {
    let (a, b) = (
        song_identity(title, artist),
        song_identity(other_title, other_artist),
    );
    !a.0.is_empty() && a.0 == b.0 && (a.1.is_empty() || b.1.is_empty() || a.1 == b.1)
}

/// 同一会话里前后两次歌曲信息的关系：
/// - `Some(true)`：同一首歌（规范化歌名相同，且歌手集合相同或一方为空）；
/// - `Some(false)`：同一首歌但署名有补全/收缩（如 `"雄之助"` -> `"雄之助、WaMi"`）；
/// - `None`：不同歌曲或不同版本（如 `(Live)`）。
pub(crate) fn song_relation(title: &str, artist: &str, other_title: &str, other_artist: &str) -> Option<bool> {
    if same_song(title, artist, other_title, other_artist) {
        return Some(true);
    }
    let (a, b) = (
        song_identity(title, artist),
        song_identity(other_title, other_artist),
    );
    if a.0.is_empty() || a.0 != b.0 {
        return None;
    }
    let within = |x: &[String], y: &[String]| x.iter().all(|s| y.contains(s));
    (within(&a.1, &b.1) || within(&b.1, &a.1)).then_some(false)
}

/// 播放器（如网易云 SMTC）有时仅上报单名主艺人，而曲库为合唱署名（如 `"雄之助"` vs `"雄之助、WaMi"`）。
/// 仅当播放侧只有一位歌手且歌名不含 `feat` 时，允许严格匹配落空后回退匹配包含该主艺人的合唱候选。
fn allow_lead_artist_duet(target_title: &str, target_artists: &[String]) -> bool {
    target_artists.len() == 1 && split_feature(&clean_title(target_title)).1.is_empty()
}

/// 匹配在线候选曲目并打分 `(匹配层级 tier, 是否非完全同名, 时长差秒数)`：
/// - 严格时长门控 `(duration * 0.025).clamp(3.5, 8.0)`，彻底拦截 30 秒试听片段与前奏相差十余秒的错版；
/// - 严格隔离伴奏版与 DJ/Remix 版；
/// - `tier 0`：歌名（保留 Live 等版本标记）与全部歌手完全一致（最高优先）；
/// - `tier 1`：歌名严格一致，播放侧仅上报单个主艺人且歌名不含 `feat` 时，回退匹配包含该主艺人的合唱候选；
/// - `tier 2..=3`：剥离 `(Live)` / `(影视原声)` 后主歌名一致，仅在已知时长且时长误差 `<= 3.5s` 时兜底启用。
pub(crate) fn score_lyric_candidate(
    target_title: &str,
    target_artist: &str,
    cand_title: &str,
    cand_artist: &str,
    target_duration: f64,
    cand_duration: f64,
) -> Option<(u8, bool, f64)> {
    if special_version_flags(target_title) != special_version_flags(cand_title) {
        return None;
    }
    let diff = if target_duration > 0.0 {
        if cand_duration <= 0.0 {
            return None;
        }
        let d = (cand_duration - target_duration).abs();
        let max_tol = (target_duration * 0.025).clamp(3.5, 8.0);
        if d > max_tol {
            return None;
        }
        d
    } else {
        0.0
    };

    let (target_key, target_artists) = song_identity(target_title, target_artist);
    let (cand_key, cand_artists) = song_identity(cand_title, cand_artist);
    if target_key.is_empty()
        || cand_key.is_empty()
        || target_artists.is_empty()
        || cand_artists.is_empty()
    {
        return None;
    }

    let exact_artists = cand_artists == target_artists;
    let subset_artists = !exact_artists
        && allow_lead_artist_duet(target_title, &target_artists)
        && (target_duration <= 0.0 || diff <= 4.5)
        && cand_artists.contains(&target_artists[0]);
    if !exact_artists && !subset_artists {
        return None;
    }

    let exact_raw_title = normalized(cand_title) == normalized(target_title);
    if cand_key == target_key {
        let tier = if exact_artists { 0 } else { 1 };
        return Some((tier, !exact_raw_title, diff));
    }

    if target_duration > 0.0 && diff <= 3.5 {
        let target_base = normalized(&strip_edition_and_live_tags(target_title));
        let cand_base = normalized(&strip_edition_and_live_tags(cand_title));
        if !target_base.is_empty() && target_base == cand_base {
            let tier = if exact_artists { 2 } else { 3 };
            return Some((tier, true, diff));
        }
    }
    None
}

pub(crate) fn search_terms(track: &str, artist: &str) -> (String, String) {
    let qt = split_feature(&clean_title(track)).0;
    let qa = split_feature(artist)
        .0
        .replace(['/', '、', ',', '，', '&', ';', '；'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (qt, qa)
}
