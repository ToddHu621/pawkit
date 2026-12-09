//! Claude Desktop Chromium `Cache_Data` 只读用量缓存解析器：
//! 零锁、零写入、零干扰地读取 `%APPDATA%\Claude\Cache\Cache_Data` 中的 `/api/organizations/*/usage` 响应，
//! 提取官方实时剩余额度百分比与 RFC3339 重置时间戳。

use crate::AiQuotaWindow;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const MAX_BODY: usize = 1024 * 1024;
const INDEX_HEADER: usize = 368;
const MAX_HASH_WALK: usize = 40_000;
const FILETIME_UNIX_DIFF_SECS: i64 = 11_644_473_600;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClaudeCacheSnapshot {
    pub updated_at_ts: i64,
    pub windows: Vec<AiQuotaWindow>,
}

fn u32_at(raw: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

fn i64_at(raw: &[u8], at: usize) -> Option<i64> {
    Some(i64::from_le_bytes(raw.get(at..at + 8)?.try_into().ok()?))
}

struct BlockfileCache {
    path: PathBuf,
    files: HashMap<PathBuf, File>,
}

impl BlockfileCache {
    fn bytes(&mut self, name: &str, offset: u64, length: usize) -> Option<Vec<u8>> {
        if length > 4 * MAX_BODY {
            return None;
        }
        let path = self.path.join(name);
        if !self.files.contains_key(&path) {
            let mut options = OpenOptions::new();
            options.read(true);
            // 与运行中的 Claude Desktop / Chromium 兼容：只读共享打开（FILE_SHARE_READ|WRITE|DELETE），绝不锁文件。
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(7);
            }
            self.files.insert(path.clone(), options.open(&path).ok()?);
        }
        let file = self.files.get_mut(&path)?;
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut raw = vec![0u8; length];
        file.read_exact(&mut raw).ok()?;
        Some(raw)
    }

    fn stream(&mut self, address: u32, length: usize) -> Option<Vec<u8>> {
        if address & 0x8000_0000 == 0 || length == 0 || length > MAX_BODY {
            return None;
        }
        let kind = (address >> 28) & 7;
        if kind == 0 {
            return self.bytes(&format!("f_{:06x}", address & 0x0fff_ffff), 0, length);
        }
        let block_size = [0usize, 36, 256, 1024, 4096, 8, 256, 256][kind as usize];
        let contiguous = (((address >> 24) & 3) as usize) + 1;
        if length > block_size * contiguous {
            return None;
        }
        let file_num = (address >> 16) & 255;
        let block_idx = (address & 0xffff) as u64;
        self.bytes(
            &format!("data_{file_num}"),
            8192 + block_idx * block_size as u64,
            length,
        )
    }

    fn read_response(
        &mut self,
        address: u32,
        entry: &[u8],
        expected_org: Option<&str>,
        earliest: i64,
        now: i64,
    ) -> Option<ClaudeCacheSnapshot> {
        if u32_at(entry, 20)? != 0 {
            return None;
        }
        let key_len = u32_at(entry, 32)? as usize;
        if key_len == 0 || key_len > 4096 {
            return None;
        }
        let long_key = u32_at(entry, 36)?;
        let key = if long_key != 0 {
            self.stream(long_key, key_len)?
        } else {
            self.stream(address, 96 + key_len)?.get(96..)?.to_vec()
        };
        if !matches_claude_usage_url(&key, expected_org) {
            return None;
        }
        // 校验 rankings 节点状态（未标记为损坏/删除）
        let rankings_addr = u32_at(entry, 8)?;
        if u32_at(&self.stream(rankings_addr, 36)?, 28)? != 0 {
            return None;
        }
        let metadata_address = u32_at(entry, 56)?;
        let metadata_len = u32_at(entry, 40)? as usize;
        let metadata = self.stream(metadata_address, metadata_len)?;
        let (at, headers) = parse_response_info(&metadata)?;
        if at < earliest - 1 || at < now - 7200 || at > now + 60 {
            return None;
        }
        let body_address = u32_at(entry, 60)?;
        let body_len = u32_at(entry, 44)? as usize;
        let body = self.stream(body_address, body_len)?;
        let snapshot = parse_usage_body(&body, headers, at, now)?;

        // 双重读校验：若运行中的 Claude Desktop 正在改写该缓存条目则安全跳过，绝不锁定或修复。
        if self.stream(address, 96)? != entry[..96]
            || self.stream(metadata_address, metadata_len)? != metadata
            || self.stream(body_address, body_len)? != body
        {
            return None;
        }
        Some(snapshot)
    }
}

fn matches_claude_usage_url(key: &[u8], expected_org: Option<&str>) -> bool {
    let Some(start) = key.windows(8).rposition(|w| w == b"https://") else {
        return false;
    };
    let Some(url_bytes) = key[start..].split(|b| *b == b'?').next() else {
        return false;
    };
    let Ok(url_str) = std::str::from_utf8(url_bytes) else {
        return false;
    };
    let Some(rest) = url_str.strip_prefix("https://claude.ai/api/organizations/") else {
        return false;
    };
    let Some(org) = rest.strip_suffix("/usage") else {
        return false;
    };
    if org.is_empty() || org.contains('/') {
        return false;
    }
    match expected_org.map(str::trim).filter(|s| !s.is_empty()) {
        Some(target) => org == target,
        None => true,
    }
}

fn parse_response_info(raw: &[u8]) -> Option<(i64, &[u8])> {
    if u32_at(raw, 0)? as usize != raw.len().checked_sub(4)? {
        return None;
    }
    let flags = u32_at(raw, 4)?;
    if flags & 255 != 3 || flags & (1 << 12) != 0 {
        return None;
    }
    let extra = if flags & (1 << 31) != 0 {
        u32_at(raw, 8)?
    } else {
        0
    };
    let mut offset = if flags & (1 << 31) != 0 { 12 } else { 8 };
    let at = i64_at(raw, offset + 8)? / 1_000_000 - FILETIME_UNIX_DIFF_SECS;
    offset += 16 + if extra & 4 != 0 { 8 } else { 0 };
    let length = u32_at(raw, offset)? as usize;
    let headers = raw.get(offset + 4..offset + 4 + length)?;
    let status_line = headers
        .split(|b| *b == 0 || *b == b'\r' || *b == b'\n')
        .next()?;
    let is_http_200 = status_line.split(|b| *b == b' ').nth(1) == Some(b"200".as_slice());
    let is_json = headers
        .windows(16)
        .any(|w| w.eq_ignore_ascii_case(b"application/json"));
    if !is_http_200 || !is_json {
        return None;
    }
    Some((at, headers))
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct RawUsageLimit {
    utilization: Option<f64>,
    used_percentage: Option<f64>,
    percent: Option<f64>,
    resets_at: serde_json::Value,
    kind: Option<String>,
}

#[derive(serde::Deserialize)]
struct RawUsagePayload {
    five_hour: Option<RawUsageLimit>,
    seven_day: Option<RawUsageLimit>,
    #[serde(default)]
    limits: Vec<RawUsageLimit>,
}

fn parse_usage_body(raw: &[u8], headers: &[u8], at: i64, now: i64) -> Option<ClaudeCacheSnapshot> {
    let mut decoded = Vec::new();
    if raw.starts_with(&[0x1f, 0x8b]) {
        flate2::read::GzDecoder::new(raw)
            .take((MAX_BODY + 1) as u64)
            .read_to_end(&mut decoded)
            .ok()?;
    } else if headers
        .windows(25)
        .any(|w| w.eq_ignore_ascii_case(b"content-encoding: deflate"))
    {
        flate2::read::ZlibDecoder::new(raw)
            .take((MAX_BODY + 1) as u64)
            .read_to_end(&mut decoded)
            .ok()?;
    } else if raw.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        // zstd 帧在本离线构建中不启用第三方解压库，安全忽略并回退至历史快照。
        return None;
    } else {
        decoded.extend_from_slice(raw);
    }

    if decoded.len() > MAX_BODY {
        return None;
    }
    let data: RawUsagePayload = serde_json::from_slice(&decoded).ok()?;
    let mut windows = Vec::new();
    for (window, kind, label, seconds) in [
        (data.five_hour, "session", "5 小时", 18_000_i64),
        (data.seven_day, "weekly_all", "本周", 604_800_i64),
    ] {
        let Some(limit) = window
            .as_ref()
            .or_else(|| data.limits.iter().find(|w| w.kind.as_deref() == Some(kind)))
        else {
            continue;
        };
        let Some(used) = limit
            .utilization
            .or(limit.used_percentage)
            .or(limit.percent)
            .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))
        else {
            continue;
        };
        let reset_at_ts = limit
            .resets_at
            .as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.timestamp())
            .filter(|&t| t > now && t > at && t <= at + seconds + 60);
        windows.push(AiQuotaWindow {
            label: label.into(),
            window_secs: Some(seconds),
            remaining_pct: (100.0 - used as f32).clamp(0.0, 100.0),
            reset_at_ts,
            count_detail: None,
        });
    }
    (!windows.is_empty()).then_some(ClaudeCacheSnapshot {
        updated_at_ts: at,
        windows,
    })
}

/// 从指定 Chromium `Cache_Data` 目录只读扫描最新的 Claude 用量缓存响应。
pub(crate) fn read_from_dir(
    path: &Path,
    expected_org: Option<&str>,
    earliest: i64,
    now: i64,
) -> Option<ClaudeCacheSnapshot> {
    let mut cache = BlockfileCache {
        path: path.to_path_buf(),
        files: HashMap::new(),
    };
    let index_len: usize = std::fs::metadata(path.join("index"))
        .ok()?
        .len()
        .try_into()
        .ok()?;
    let index = cache.bytes("index", 0, index_len)?;
    if u32_at(&index, 0)? != 0xc103_cac3
        || !matches!(u32_at(&index, 4)?, 0x20000 | 0x20001 | 0x30000)
    {
        return None;
    }
    let table_len = match u32_at(&index, 28)? {
        0 => 65_536,
        n => n as usize,
    };
    if !table_len.is_power_of_two()
        || table_len > (4 * MAX_BODY - INDEX_HEADER) / 4
        || index.len() != INDEX_HEADER + 4 * table_len
    {
        return None;
    }

    let mut seen = HashSet::new();
    let mut latest: Option<ClaudeCacheSnapshot> = None;
    for (bucket, head) in index[INDEX_HEADER..].as_chunks::<4>().0.iter().enumerate() {
        let mut address = u32_at(head, 0)?;
        while address != 0 && seen.len() < MAX_HASH_WALK && seen.insert(address) {
            let Some(entry) = cache.stream(address, 256) else {
                break;
            };
            let current = address;
            address = u32_at(&entry, 4)?;
            if (u32_at(&entry, 0)? as usize) & (table_len - 1) != bucket {
                break;
            }
            if let Some(snap) = cache.read_response(current, &entry, expected_org, earliest, now) {
                if cache
                    .bytes("index", (INDEX_HEADER + bucket * 4) as u64, 4)?
                    .as_slice()
                    != head.as_slice()
                {
                    break;
                }
                if latest
                    .as_ref()
                    .is_none_or(|prev| snap.updated_at_ts > prev.updated_at_ts)
                {
                    latest = Some(snap);
                }
            }
        }
    }
    latest
}

pub(crate) fn claude_cache_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        dirs.push(appdata.join("Claude").join("Cache").join("Cache_Data"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("Claude").join("Cache").join("Cache_Data"));
        if let Ok(entries) = std::fs::read_dir(local.join("Packages")) {
            for entry in entries.flatten() {
                let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if lower.starts_with("claude_") || lower.starts_with("anthropicpbc.claude_") {
                    dirs.push(
                        entry
                            .path()
                            .join("LocalCache")
                            .join("Roaming")
                            .join("Claude")
                            .join("Cache")
                            .join("Cache_Data"),
                    );
                }
            }
        }
    }
    dirs
}

pub(crate) fn has_claude_cache_dir() -> bool {
    claude_cache_dirs()
        .into_iter()
        .any(|dir| dir.join("index").is_file())
}

pub(crate) fn read_latest_claude_cache(
    expected_org: Option<&str>,
    now: i64,
) -> Option<ClaudeCacheSnapshot> {
    let earliest = now - 7200;
    let mut latest: Option<ClaudeCacheSnapshot> = None;
    for dir in claude_cache_dirs() {
        if !dir.join("index").is_file() {
            continue;
        }
        if let Some(snap) = read_from_dir(&dir, expected_org, earliest, now) {
            if latest
                .as_ref()
                .is_none_or(|prev| snap.updated_at_ts > prev.updated_at_ts)
            {
                latest = Some(snap);
            }
        }
    }
    latest
}

#[cfg(test)]
pub(crate) fn write_fixture_with_headers(
    path: &Path,
    org: &str,
    at: i64,
    headers: &[u8],
    body: &[u8],
) {
    use std::fs;
    fs::create_dir_all(path).unwrap();
    let mut index = vec![0u8; INDEX_HEADER + 16 * 4];
    index[..4].copy_from_slice(&0xc103_cac3u32.to_le_bytes());
    index[4..8].copy_from_slice(&0x30000u32.to_le_bytes());
    index[28..32].copy_from_slice(&16i32.to_le_bytes());
    index[372..376].copy_from_slice(&0xa001_0000u32.to_le_bytes());
    fs::write(path.join("index"), index).unwrap();

    let mut metadata = vec![0u8; 28];
    metadata[4..8].copy_from_slice(&3u32.to_le_bytes());
    let filetime = ((at + FILETIME_UNIX_DIFF_SECS) * 1_000_000).to_le_bytes();
    metadata[8..16].copy_from_slice(&filetime);
    metadata[16..24].copy_from_slice(&filetime);
    metadata[24..28].copy_from_slice(&(headers.len() as u32).to_le_bytes());
    metadata.extend_from_slice(headers);
    while !metadata.len().is_multiple_of(4) {
        metadata.push(0);
    }
    let payload_size = (metadata.len() - 4) as u32;
    metadata[..4].copy_from_slice(&payload_size.to_le_bytes());

    let mut entries = vec![0u8; 8192 + 256];
    let entry = &mut entries[8192..];
    let key = format!("1/0/https://claude.ai/api/organizations/{org}/usage");
    entry[..4].copy_from_slice(&1u32.to_le_bytes());
    entry[8..12].copy_from_slice(&0x9000_0000u32.to_le_bytes());
    entry[32..36].copy_from_slice(&(key.len() as u32).to_le_bytes());
    entry[40..44].copy_from_slice(&(metadata.len() as i32).to_le_bytes());
    entry[44..48].copy_from_slice(&(body.len() as i32).to_le_bytes());
    entry[56..60].copy_from_slice(&0xb002_0000u32.to_le_bytes());
    entry[60..64].copy_from_slice(&0x8000_0001u32.to_le_bytes());
    entry[96..96 + key.len()].copy_from_slice(key.as_bytes());

    fs::write(path.join("data_0"), vec![0u8; 8192 + 36]).unwrap();
    fs::write(path.join("data_1"), entries).unwrap();
    let mut data2 = vec![0u8; 8192 + 1024];
    data2[8192..8192 + metadata.len()].copy_from_slice(&metadata);
    fs::write(path.join("data_2"), data2).unwrap();
    fs::write(path.join("f_000001"), body).unwrap();
}

#[cfg(test)]
fn write_fixture(path: &Path, org: &str, at: i64, body: &[u8]) {
    write_fixture_with_headers(
        path,
        org,
        at,
        b"HTTP/1.1 200 OK\0content-type: application/json\0\0",
        body,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_cache_dir() -> PathBuf {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("pawkit-claude-cache-{nanos}-{seq}"));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn sample_body(at: i64) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "five_hour": {
                "utilization": 24,
                "resets_at": chrono::DateTime::from_timestamp(at + 3600, 0).unwrap().to_rfc3339()
            },
            "seven_day": {
                "utilization": 84,
                "resets_at": chrono::DateTime::from_timestamp(at + 86400, 0).unwrap().to_rfc3339()
            }
        }))
        .unwrap()
    }

    #[test]
    fn desktop_cache_reads_plain_json_and_official_resets_without_mutating_files() {
        let path = temp_cache_dir();
        let now = chrono::Utc::now().timestamp();
        write_fixture(&path, "local-org", now - 10, &sample_body(now - 10));

        let before: Vec<(PathBuf, Vec<u8>)> = std::fs::read_dir(&path)
            .unwrap()
            .map(|e| {
                let p = e.unwrap().path();
                let b = std::fs::read(&p).unwrap();
                (p, b)
            })
            .collect();

        let snap = read_from_dir(&path, Some("local-org"), now - 20, now)
            .expect("应读取缓存中的 5 小时与本周额度及官方重置时间");
        assert_eq!(snap.updated_at_ts, now - 10);
        assert_eq!(snap.windows.len(), 2);
        assert_eq!(snap.windows[0].label, "5 小时");
        assert_eq!(snap.windows[0].window_secs, Some(18_000));
        assert_eq!(snap.windows[0].remaining_pct, 76.0);
        assert_eq!(snap.windows[0].reset_at_ts, Some(now - 10 + 3600));
        assert_eq!(snap.windows[1].label, "本周");
        assert_eq!(snap.windows[1].window_secs, Some(604_800));
        assert_eq!(snap.windows[1].remaining_pct, 16.0);
        assert_eq!(snap.windows[1].reset_at_ts, Some(now - 10 + 86400));

        // 未指定 org 时也应自动匹配任意 `/api/organizations/*/usage`
        let any_org = read_from_dir(&path, None, now - 20, now).expect("通配 org 应成功读取");
        assert_eq!(any_org, snap);

        for (file_path, orig_bytes) in before {
            assert_eq!(std::fs::read(file_path).unwrap(), orig_bytes);
        }
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn desktop_cache_rejects_mismatched_org_stale_and_future_responses() {
        let path = temp_cache_dir();
        let now = chrono::Utc::now().timestamp();
        write_fixture(&path, "other-org", now, &sample_body(now));
        assert!(read_from_dir(&path, Some("local-org"), now - 20, now).is_none());

        for bad_at in [now - 7201, now - 120, now + 61] {
            write_fixture(&path, "local-org", bad_at, &sample_body(bad_at));
            assert!(
                read_from_dir(&path, Some("local-org"), now - 20, now).is_none(),
                "timestamp {bad_at} should be rejected"
            );
        }
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn desktop_cache_decodes_gzip_and_deflate_and_rejects_corrupt_or_oversized() {
        let path = temp_cache_dir();
        let now = chrono::Utc::now().timestamp();
        let raw = sample_body(now);

        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&raw).unwrap();
        let gz_bytes = gz.finish().unwrap();
        write_fixture(&path, "local-org", now, &gz_bytes);
        let snap_gz = read_from_dir(&path, Some("local-org"), now, now)
            .expect("应成功解压 gzip 响应");
        assert_eq!(snap_gz.windows.len(), 2);
        assert!(snap_gz.windows.iter().all(|w| w.reset_at_ts.is_some()));

        let mut zl = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        zl.write_all(&raw).unwrap();
        let zl_bytes = zl.finish().unwrap();
        write_fixture_with_headers(
            &path,
            "local-org",
            now,
            b"HTTP/1.1 200 OK\0content-type: application/json\0content-encoding: deflate\0\0",
            &zl_bytes,
        );
        let snap_zl = read_from_dir(&path, Some("local-org"), now, now)
            .expect("应成功解压 deflate 响应");
        assert_eq!(snap_zl.windows.len(), 2);

        // 截断 gzip、非法 JSON、解压后超过 MAX_BODY 的膨胀包、损坏 index 均应拒绝
        let mut bomb = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        bomb.write_all(&vec![b' '; MAX_BODY + 1]).unwrap();
        let bomb_bytes = bomb.finish().unwrap();

        for corrupt in [
            gz_bytes[..gz_bytes.len() - 4].to_vec(),
            b"not-valid-json".to_vec(),
            bomb_bytes,
        ] {
            write_fixture(&path, "local-org", now, &corrupt);
            assert!(read_from_dir(&path, Some("local-org"), now, now).is_none());
        }

        std::fs::write(path.join("index"), [0u8; 32]).unwrap();
        assert!(read_from_dir(&path, Some("local-org"), now, now).is_none());
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn desktop_cache_handles_limits_array_and_invalid_resets_safely() {
        let path = temp_cache_dir();
        let now = chrono::Utc::now().timestamp();
        let payload = json!({
            "limits": [{
                "kind": "weekly_all",
                "percent": 84,
                "resets_at": chrono::DateTime::from_timestamp(now + 86400, 0).unwrap().to_rfc3339()
            }]
        });
        write_fixture(&path, "org-a", now, &serde_json::to_vec(&payload).unwrap());
        let snap = read_from_dir(&path, None, now, now).unwrap();
        assert_eq!(snap.windows.len(), 1);
        assert_eq!(snap.windows[0].label, "本周");
        assert_eq!(snap.windows[0].remaining_pct, 16.0);
        assert_eq!(snap.windows[0].reset_at_ts, Some(now + 86400));

        // 过期/无时区/非法的 resets_at 应置为 None 但保留窗口剩余百分比
        for reset in [
            serde_json::Value::Null,
            json!("bad-date"),
            json!("2030-01-01T12:00:00"),
            json!(chrono::DateTime::from_timestamp(now - 5, 0).unwrap().to_rfc3339()),
        ] {
            let p = json!({ "five_hour": { "utilization": 25, "resets_at": reset } });
            write_fixture(&path, "org-a", now - 10, &serde_json::to_vec(&p).unwrap());
            let s = read_from_dir(&path, Some("org-a"), now - 20, now).unwrap();
            assert_eq!(s.windows[0].remaining_pct, 75.0);
            assert_eq!(s.windows[0].reset_at_ts, None);
        }
        let _ = std::fs::remove_dir_all(path);
    }

    #[cfg(windows)]
    #[test]
    fn desktop_cache_reads_files_held_open_with_share_mode_7() {
        use std::os::windows::fs::OpenOptionsExt;
        let path = temp_cache_dir();
        let now = chrono::Utc::now().timestamp();
        write_fixture(&path, "local-org", now, &sample_body(now));
        let held = OpenOptions::new()
            .read(true)
            .access_mode(0x8001_0000)
            .share_mode(7)
            .open(path.join("index"))
            .unwrap();
        assert!(read_from_dir(&path, Some("local-org"), now, now).is_some());
        drop(held);
        let _ = std::fs::remove_dir_all(path);
    }
}
