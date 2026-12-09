use crate::matching::{normalized, romanized, song_identity};
use crate::model::{FetchError, LyricWord, LyricsDoc, MAX_TEXT};
use crate::parser::{parse_krc, parse_lrc, parse_plain};
use crate::providers::parse_netease_lyric_json;
use crate::service::TrackProbe;
use regex::Regex;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

const NEGATIVE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_CACHE_FILES: usize = 500;
const MAX_CACHE_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) fn read_text_bounded(path: &Path, limit: usize) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > limit as u64 {
        return None;
    }
    let mut raw = String::new();
    file.take(limit as u64 + 1).read_to_string(&mut raw).ok()?;
    (raw.len() <= limit).then_some(raw)
}

fn sanitize_filename_component(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// 在用户指定的本地歌词目录中查找 `.lrc` 文件（纯本地操作，0 网络请求）。
pub fn find_local_lrc(local_dir: &str, title: &str, artist: &str) -> Option<LyricsDoc> {
    let dir = Path::new(local_dir.trim());
    if local_dir.trim().is_empty() || !dir.is_dir() {
        return None;
    }
    let t = sanitize_filename_component(title);
    let a = sanitize_filename_component(artist);
    if t.is_empty() {
        return None;
    }
    let mut candidates = Vec::new();
    if !a.is_empty() {
        candidates.push(dir.join(format!("{t} - {a}.lrc")));
        candidates.push(dir.join(format!("{a} - {t}.lrc")));
    }
    candidates.push(dir.join(format!("{t}.lrc")));

    for path in candidates {
        if let Some(raw) = read_text_bounded(&path, MAX_TEXT) {
            let mut doc = parse_lrc(&raw);
            if doc.synced || !doc.lines.is_empty() {
                doc.source_label = "本地 LRC".into();
                return Some(doc);
            }
            let mut plain = parse_plain(&raw);
            if !plain.lines.is_empty() {
                plain.source_label = "本地文本".into();
                return Some(plain);
            }
        }
    }
    None
}

pub(crate) fn netease_id_cache_path(id: u64) -> PathBuf {
    pawkit_core::fs_util::config_dir()
        .join("lyrics")
        .join(format!("netease-{id}.lrc"))
}

pub(crate) fn read_player_native_cache(track: &TrackProbe, with_trans: bool) -> Option<LyricsDoc> {
    if track.source.eq_ignore_ascii_case("cloudmusic.exe") {
        if let Some(id) = track.song_id.filter(|id| *id > 0) {
            if let Some(doc) = read_netease_local_cache(id, with_trans) {
                return Some(doc);
            }
        }
    }
    if track.source.to_ascii_lowercase().contains("kugou") {
        if let Some(doc) = read_kugou_local_krc(&track.title, &track.artist, track.duration_secs) {
            return Some(doc);
        }
    }
    if track.source.eq_ignore_ascii_case("kwmusic.exe") {
        if let Some(doc) = read_kuwo_local_lrc(&track.title, &track.artist) {
            return Some(doc);
        }
    }
    None
}

fn read_netease_local_cache(id: u64, with_trans: bool) -> Option<LyricsDoc> {
    let local_app = std::env::var_os("LOCALAPPDATA")?;
    let path = PathBuf::from(local_app)
        .join("NetEase/CloudMusic/Cache/Lyric")
        .join(id.to_string());
    read_netease_local_cache_file(&path, with_trans)
}

pub(crate) fn read_netease_local_cache_file(path: &Path, with_trans: bool) -> Option<LyricsDoc> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_TEXT as u64 {
        return None;
    }
    let mut raw = String::new();
    file.take(MAX_TEXT as u64 + 1).read_to_string(&mut raw).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{') {
        let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
        let mut doc = parse_netease_lyric_json(&val, with_trans).ok()?;
        doc.source_label = "网易云本地缓存".into();
        return doc.synced.then_some(doc);
    }
    let mut doc = parse_lrc(trimmed);
    doc.source_label = "网易云本地缓存".into();
    (doc.synced && doc.lines.iter().any(|l| !l.text.is_empty())).then_some(doc)
}

fn decode_krc_bytes(bytes: &[u8]) -> Option<String> {
    const LIMIT: usize = 2 * 1024 * 1024;
    const KEY: [u8; 16] = [
        0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2, 0x6e,
        0x69,
    ];
    if bytes.len() > LIMIT {
        return None;
    }
    let xor: Vec<u8> = bytes
        .strip_prefix(b"krc1")?
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KEY[i % KEY.len()])
        .collect();
    let mut raw = String::new();
    flate2::read::ZlibDecoder::new(xor.as_slice())
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut raw)
        .ok()?;
    (raw.len() <= LIMIT).then_some(raw)
}

fn read_kugou_local_krc(title: &str, artist: &str, duration: f64) -> Option<LyricsDoc> {
    if title.trim().is_empty() || artist.trim().is_empty() {
        return None;
    }
    let ini = PathBuf::from(std::env::var_os("APPDATA")?).join("KuGou8/KuGou.ini");
    let root = std::fs::File::open(ini)
        .ok()
        .and_then(|file| {
            let mut bytes = Vec::new();
            file.take(65537).read_to_end(&mut bytes).ok()?;
            if bytes.len() > 65536 {
                return None;
            }
            let text = if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
                String::from_utf16(
                    &rest
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|&b| u16::from_le_bytes(b))
                        .collect::<Vec<_>>(),
                )
                .ok()?
            } else {
                String::from_utf8(bytes).ok()?
            };
            text.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                (k.trim().eq_ignore_ascii_case("LyricPath") && !v.trim().is_empty())
                    .then(|| PathBuf::from(v.trim()))
            })
        })
        .unwrap_or_else(|| {
            PathBuf::from(format!(
                "{}\\KuGou\\Lyric",
                std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
            ))
        });

    read_kugou_directory(&root, title, artist, duration)
}

pub(crate) fn read_kugou_directory(root: &Path, title: &str, artist: &str, duration: f64) -> Option<LyricsDoc> {
    let identity = song_identity(title, artist);
    if identity.1.is_empty() {
        return None;
    }
    static SUFFIX: OnceLock<Regex> = OnceLock::new();
    let suffix =
        SUFFIX.get_or_init(|| Regex::new(r"(?i)-[0-9a-f]{32}(?:-[0-9a-f]+){0,2}$").unwrap());
    let mut files = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if !path.extension()?.eq_ignore_ascii_case("krc") {
                return None;
            }
            let stem = suffix.replace(path.file_stem()?.to_str()?, "");
            let (singer, name) = stem.split_once(" - ")?;
            if song_identity(name, singer) != identity {
                return None;
            }
            let meta = entry.metadata().ok()?;
            (meta.is_file() && meta.len() <= 2 * 1024 * 1024)
                .then_some((meta.modified().ok(), path))
        })
        .collect::<Vec<_>>();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));

    for (_, path) in files {
        let mut bytes = Vec::new();
        let Ok(file) = std::fs::File::open(path) else {
            continue;
        };
        if file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes).is_err() {
            continue;
        }
        let Some(raw) = decode_krc_bytes(&bytes) else {
            continue;
        };
        if duration > 0.0 {
            if let Some(total) = raw
                .lines()
                .find_map(|l| l.trim_start_matches('\u{feff}').strip_prefix("[total:")?.strip_suffix(']'))
                .and_then(|s| s.trim().parse::<u32>().ok())
            {
                if total > 0 && (total as f64 / 1000.0 - duration).abs() > 2.5 {
                    continue;
                }
            }
        }
        let mut doc = parse_krc(&raw);
        if doc.synced && !romanized(title, &doc) {
            let offset_ms = raw
                .lines()
                .find_map(|l| l.trim_start_matches('\u{feff}').strip_prefix("[offset:")?.strip_suffix(']'))
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or_default();
            if offset_ms != 0 {
                let off = offset_ms as f32 / 1000.0;
                for line in &mut doc.lines {
                    line.time_secs = (line.time_secs + off).max(0.0);
                }
                for words in &mut doc.line_words {
                    for word in words {
                        word.start_secs = (word.start_secs + off).max(0.0);
                    }
                }
            }
            return Some(doc);
        }
    }
    None
}

fn read_kuwo_local_lrc(title: &str, artist: &str) -> Option<LyricsDoc> {
    let t = sanitize_filename_component(title);
    let a = sanitize_filename_component(artist);
    if t.is_empty() || a.is_empty() {
        return None;
    }
    let prog = std::env::var_os("PROGRAMDATA")?;
    let ini = PathBuf::from(prog).join("kuwodata/kwmusic2013/Conf/user/config.ini");
    let raw_ini = read_text_bounded(&ini, MAX_TEXT)?;
    let lrc_dir = raw_ini.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim().eq_ignore_ascii_case("LrcSavePath") && !v.trim().is_empty())
            .then(|| PathBuf::from(v.trim()))
    })?;
    let path = lrc_dir.join(format!("{a}-{t}.lrc"));
    let text = read_text_bounded(&path, MAX_TEXT)?;
    let mut doc = parse_lrc(&text);
    doc.source_label = "酷我本地".into();
    doc.synced.then_some(doc)
}

pub(crate) fn cache_path(track: &str, artist: &str, duration: f64) -> PathBuf {
    let key = format!("{}|{}|{duration:.0}", normalized(track), normalized(artist));
    let hash = key
        .bytes()
        .fold(14695981039346656037u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211));
    pawkit_core::fs_util::config_dir()
        .join("lyrics")
        .join(format!("{hash:016x}.lrc"))
}

fn negative_path(path: &Path) -> PathBuf {
    path.with_extension("none")
}

pub(crate) fn read_cache(path: &Path) -> Option<LyricsDoc> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_TEXT as u64 {
        return None;
    }
    let mut raw = String::new();
    file.take(MAX_TEXT as u64 + 1).read_to_string(&mut raw).ok()?;
    let mut doc = parse_lrc(&raw);
    doc.source_label = "本地缓存".into();
    (doc.synced && doc.lines.iter().any(|l| !l.text.is_empty())).then_some(doc)
}

fn format_lrc_timestamp(secs: f32) -> String {
    let clamped = if secs.is_finite() && secs > 0.0 {
        secs
    } else {
        0.0
    };
    let total_ms = (f64::from(clamped) * 1000.0).round() as u64;
    let mins = total_ms / 60_000;
    let rem_ms = total_ms % 60_000;
    let whole_secs = rem_ms / 1000;
    let ms = rem_ms % 1000;
    format!("{mins:02}:{whole_secs:02}.{ms:03}")
}

fn format_cached_line_body(text: &str, words: &[LyricWord]) -> String {
    if words.is_empty() || text.is_empty() {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let total = chars.len();
    let mut out = String::with_capacity(text.len() + words.len() * 12);
    let mut cursor = 0usize;
    let mut last_end: Option<f32> = None;
    for word in words {
        if word.char_start < cursor || word.char_end <= word.char_start || word.char_end > total {
            return text.to_string();
        }
        if word.char_start > cursor {
            for &ch in &chars[cursor..word.char_start] {
                out.push(ch);
            }
        }
        out.push('<');
        out.push_str(&format_lrc_timestamp(word.start_secs));
        out.push('>');
        for &ch in &chars[word.char_start..word.char_end] {
            out.push(ch);
        }
        cursor = word.char_end;
        last_end = (word.duration_secs.is_finite() && word.duration_secs > 0.0)
            .then_some(word.start_secs + word.duration_secs);
    }
    if cursor < total {
        for &ch in &chars[cursor..total] {
            out.push(ch);
        }
    }
    if let Some(end_secs) = last_end {
        out.push('<');
        out.push_str(&format_lrc_timestamp(end_secs));
        out.push('>');
    }
    out
}

pub(crate) fn enforce_cache_budget(dir: &Path, keep: &Path, max_files: usize, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    let mut total_bytes: u64 = 0;
    for entry in rd.flatten() {
        let path = entry.path();
        let is_cache_ext = matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("lrc" | "none")
        );
        if !is_cache_ext {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        total_bytes = total_bytes.saturating_add(len);
        let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        entries.push((mtime, len, path));
    }
    if entries.len() <= max_files && total_bytes <= max_bytes {
        return;
    }
    entries.sort_by_key(|(mtime, _, _)| *mtime);
    let mut remaining_files = entries.len();
    for (_, len, path) in entries {
        if remaining_files <= max_files && total_bytes <= max_bytes {
            break;
        }
        if path == keep {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            remaining_files = remaining_files.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(len);
        }
    }
}

pub(crate) fn write_cache(path: &Path, doc: &LyricsDoc) {
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let mut raw = String::new();
    for (idx, line) in doc.lines.iter().enumerate() {
        let ts = format_lrc_timestamp(line.time_secs);
        let body = format_cached_line_body(&line.text, doc.line_words_at(idx));
        raw.push_str(&format!("[{ts}]{body}\n"));
        if let Some(tr) = &line.translation {
            raw.push_str(&format!("[{ts}]{tr}\n"));
        }
    }
    let _ = pawkit_core::fs_util::atomic_write(path, raw.as_bytes());
    if let Some(parent) = path.parent() {
        enforce_cache_budget(parent, path, MAX_CACHE_FILES, MAX_CACHE_BYTES);
    }
}

pub(crate) fn read_negative(path: &Path) -> Option<Result<LyricsDoc, FetchError>> {
    let path = negative_path(path);
    let file = std::fs::File::open(&path).ok()?;
    let meta = file.metadata().ok()?;
    if meta.len() > MAX_TEXT as u64
        || meta
            .modified()
            .ok()?
            .elapsed()
            .map_or(true, |age| age > NEGATIVE_TTL)
    {
        return None;
    }
    let mut raw = String::new();
    file.take(MAX_TEXT as u64).read_to_string(&mut raw).ok()?;
    let doc = parse_plain(&raw);
    Some(if doc.lines.is_empty() {
        Err(FetchError::NotFound)
    } else {
        Ok(doc)
    })
}

pub(crate) fn write_negative(path: &Path, plain: Option<&LyricsDoc>) {
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let raw = plain
        .map(|d| {
            d.lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let neg = negative_path(path);
    let _ = pawkit_core::fs_util::atomic_write(&neg, raw.as_bytes());
    if let Some(parent) = neg.parent() {
        enforce_cache_budget(parent, &neg, MAX_CACHE_FILES, MAX_CACHE_BYTES);
    }
}
