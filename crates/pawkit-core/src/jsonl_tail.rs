//! 通用、零全局状态的增量 JSONL 尾随读取器与文件头指纹工具：
//! - Windows 共享只读打开（`FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`），绝不阻塞外部写入、重命名或归档；
//! - 严格换行提交偏移（newline-committed offset）：遇到未以 `\n` 结尾的半行时绝不推进 `committed_offset`；
//! - 超大文件冷启动头部 + 有界尾部窗口保护（`cold_tail_window_bytes`），避免冷启动全量扫描 GB 级日志；
//! - 截断与同长度替换检测（`file_len` + 首 256 字节 FNV-1a 64 位头部指纹）。

use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::UNIX_EPOCH;

const READER_BUF_BYTES: usize = 64 * 1024;
const HEAD_HASH_BYTES: usize = 256;
const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFingerprint {
    pub file_len: u64,
    pub mtime_ts: i64,
    pub mtime_nanos: u32,
    pub head_hash: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TailCursor {
    pub file_len: u64,
    pub mtime_ts: i64,
    pub mtime_nanos: u32,
    pub head_hash: u64,
    pub committed_offset: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TailOptions {
    pub max_line_bytes: usize,
    pub cold_tail_window_bytes: Option<u64>,
    pub emit_unterminated_eof: bool,
}

impl Default for TailOptions {
    fn default() -> Self {
        Self {
            max_line_bytes: 4 * 1024 * 1024,
            cold_tail_window_bytes: None,
            emit_unterminated_eof: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TailReadOutcome {
    pub committed_offset: u64,
    pub bytes_read: u64,
    pub lines_emitted: usize,
    pub reset_occurred: bool,
    pub skipped_cold_prefix: bool,
}

/// 以非阻塞共享只读模式打开文件：在 Windows 上启用 `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`，
/// 确保不会与正在写入、轮转或归档该文件的外部进程产生句柄锁定冲突。
pub fn open_shared_read(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ (0x1) | FILE_SHARE_WRITE (0x2) | FILE_SHARE_DELETE (0x4)
        opts.share_mode(0x1 | 0x2 | 0x4);
    }
    opts.open(path)
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV1A_OFFSET_BASIS;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    hash
}

fn meta_len_and_mtime(meta: &std::fs::Metadata) -> (u64, i64, u32) {
    let len = meta.len();
    let (mtime_ts, mtime_nanos) = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs() as i64, d.subsec_nanos()))
        .unwrap_or((0, 0));
    (len, mtime_ts, mtime_nanos)
}

fn read_head_bytes(file: &mut File, buf: &mut [u8; HEAD_HASH_BYTES]) -> io::Result<usize> {
    file.seek(SeekFrom::Start(0))?;
    let mut total = 0usize;
    while total < buf.len() {
        match file.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(total)
}

/// 读取文件长度、修改时间与首至多 256 字节的 FNV-1a 64 位头部哈希指纹。
pub fn read_file_fingerprint(path: &Path) -> io::Result<FileFingerprint> {
    let mut file = open_shared_read(path)?;
    let (file_len, mtime_ts, mtime_nanos) = meta_len_and_mtime(&file.metadata()?);
    let mut head = [0u8; HEAD_HASH_BYTES];
    let n = read_head_bytes(&mut file, &mut head)?;
    Ok(FileFingerprint {
        file_len,
        mtime_ts,
        mtime_nanos,
        head_hash: fnv1a_64(&head[..n]),
    })
}

/// 原始字节子串包含检测（用于 UTF-8 校验与 JSON 解析前的零分配快速预过滤）。
pub fn bytes_contains(haystack: &[u8], needle: &[u8]) -> bool {
    let Some((&first, rest)) = needle.split_first() else {
        return true;
    };
    if haystack.len() < needle.len() {
        return false;
    }
    let last_start = haystack.len() - needle.len();
    let mut i = 0;
    while i <= last_start {
        if let Some(rel) = haystack[i..=last_start].iter().position(|&b| b == first) {
            let pos = i + rel;
            if haystack[pos + 1..pos + needle.len()] == *rest {
                return true;
            }
            i = pos + 1;
        } else {
            break;
        }
    }
    false
}

/// 读取文件首行（上限 `max_bytes` 字节），自动剥离 UTF-8 BOM 与行尾 `\r`。
/// - 空文件、空行或首行在到达 `\n` / EOF 前超过 `max_bytes` 时返回 `Ok(None)`；
/// - 若在 `max_bytes` 内到达 EOF 且无 `\n`，仍返回 `Ok(Some(line))`。
pub fn read_first_line(path: &Path, max_bytes: usize) -> io::Result<Option<String>> {
    if max_bytes == 0 {
        return Ok(None);
    }
    let file = open_shared_read(path)?;
    let mut reader = BufReader::with_capacity(READER_BUF_BYTES.min(max_bytes.max(1024)), file);
    let mut line_buf: Vec<u8> = Vec::new();
    let mut read_any = false;

    loop {
        let chunk = match reader.fill_buf() {
            Ok(buf) => buf,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if chunk.is_empty() {
            break;
        }
        read_any = true;
        let (take, found_nl) = match chunk.iter().position(|&b| b == b'\n') {
            Some(pos) => (pos + 1, true),
            None => (chunk.len(), false),
        };
        let payload_len = if found_nl { take - 1 } else { take };
        if line_buf.len() + payload_len > max_bytes {
            return Ok(None);
        }
        line_buf.extend_from_slice(&chunk[..payload_len]);
        reader.consume(take);
        if found_nl {
            break;
        }
    }

    if !read_any {
        return Ok(None);
    }

    let mut slice = line_buf.as_slice();
    if slice.ends_with(b"\r") {
        slice = &slice[..slice.len() - 1];
    }
    if slice.starts_with(b"\xEF\xBB\xBF") {
        slice = &slice[3..];
    }
    if slice.is_empty() {
        return Ok(None);
    }
    match std::str::from_utf8(slice) {
        Ok(text) => Ok(Some(text.to_owned())),
        Err(_) => Ok(None),
    }
}

/// 增量尾随读取 JSONL 文件：
/// - 元数据 `(file_len, mtime_ts, mtime_nanos)` 未变化且已提交到文件末尾时直接返回（零文件打开）；
/// - 文件截断或头部内容变化时自动重置 `cursor.committed_offset = 0` 并置 `reset_occurred = true`；
/// - `start_offset == 0` 且文件大于 `opts.cold_tail_window_bytes` 时直接跳至末尾窗口并丢弃首个残缺行片段；
/// - 仅在遇到 `\n` 后提交 `committed_offset`，EOF 半行绝不提前推进偏移。
pub fn tail_jsonl_incremental<F>(
    path: &Path,
    cursor: &mut TailCursor,
    opts: TailOptions,
    needles: &[&[u8]],
    mut on_line: F,
) -> io::Result<TailReadOutcome>
where
    F: FnMut(&str),
{
    let meta = std::fs::metadata(path)?;
    let (meta_len, meta_mtime_ts, meta_mtime_nanos) = meta_len_and_mtime(&meta);
    if cursor.file_len == meta_len
        && cursor.mtime_ts == meta_mtime_ts
        && cursor.mtime_nanos == meta_mtime_nanos
        && meta_len == cursor.committed_offset
        && (meta_len == 0 || cursor.head_hash != 0)
    {
        return Ok(TailReadOutcome {
            committed_offset: cursor.committed_offset,
            bytes_read: 0,
            lines_emitted: 0,
            reset_occurred: false,
            skipped_cold_prefix: false,
        });
    }

    let mut file = open_shared_read(path)?;
    let (file_len, mtime_ts, mtime_nanos) = meta_len_and_mtime(&file.metadata()?);
    let mut head_buf = [0u8; HEAD_HASH_BYTES];
    let head_len = read_head_bytes(&mut file, &mut head_buf)?;
    let new_head_hash = fnv1a_64(&head_buf[..head_len]);

    let mut reset_occurred = false;
    let mut start_offset = cursor.committed_offset;
    if cursor.committed_offset > 0 {
        let prev_head_len = cursor.file_len.min(HEAD_HASH_BYTES as u64) as usize;
        let replaced_or_truncated = if file_len < cursor.committed_offset {
            true
        } else if prev_head_len > 0 {
            head_len < prev_head_len || fnv1a_64(&head_buf[..prev_head_len]) != cursor.head_hash
        } else {
            false
        };
        if replaced_or_truncated {
            start_offset = 0;
            cursor.committed_offset = 0;
            reset_occurred = true;
        }
    }

    let mut skipped_cold_prefix = false;
    let mut seek_offset = start_offset;
    if start_offset == 0 {
        if let Some(win) = opts.cold_tail_window_bytes {
            if win > 0 && file_len > win {
                seek_offset = file_len - win;
                skipped_cold_prefix = true;
            }
        }
    }

    file.seek(SeekFrom::Start(seek_offset))?;
    let mut reader = BufReader::with_capacity(READER_BUF_BYTES, file);
    let mut offset = seek_offset;
    let mut bytes_read = 0u64;
    let mut lines_emitted = 0usize;
    let mut committed_offset = start_offset;

    if skipped_cold_prefix {
        // 丢弃跳跃窗口起始位置的第一段残缺行，直到并包含第一个 `\n`。
        let mut found_boundary = false;
        loop {
            let chunk = match reader.fill_buf() {
                Ok(buf) => buf,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if chunk.is_empty() {
                break;
            }
            if let Some(pos) = chunk.iter().position(|&b| b == b'\n') {
                let take = pos + 1;
                reader.consume(take);
                offset = offset.saturating_add(take as u64);
                bytes_read = bytes_read.saturating_add(take as u64);
                found_boundary = true;
                break;
            }
            let take = chunk.len();
            reader.consume(take);
            offset = offset.saturating_add(take as u64);
            bytes_read = bytes_read.saturating_add(take as u64);
        }
        if !found_boundary {
            cursor.file_len = file_len.max(offset);
            cursor.mtime_ts = mtime_ts;
            cursor.mtime_nanos = mtime_nanos;
            cursor.head_hash = new_head_hash;
            cursor.committed_offset = 0;
            return Ok(TailReadOutcome {
                committed_offset: 0,
                bytes_read,
                lines_emitted: 0,
                reset_occurred,
                skipped_cold_prefix,
            });
        }
        committed_offset = offset;
    }

    let mut line_buf: Vec<u8> = Vec::new();
    loop {
        line_buf.clear();
        let line_start_offset = offset;
        let mut oversized = false;
        let mut read_any = false;
        let mut found_nl = false;

        loop {
            let chunk = match reader.fill_buf() {
                Ok(buf) => buf,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if chunk.is_empty() {
                break;
            }
            read_any = true;

            let (take, nl) = match chunk.iter().position(|&b| b == b'\n') {
                Some(pos) => (pos + 1, true),
                None => (chunk.len(), false),
            };

            if !oversized {
                let payload_len = if nl { take - 1 } else { take };
                if line_buf.len() + payload_len > opts.max_line_bytes {
                    oversized = true;
                    line_buf.clear();
                    line_buf.shrink_to(READER_BUF_BYTES);
                } else {
                    line_buf.extend_from_slice(&chunk[..payload_len]);
                }
            }

            reader.consume(take);
            offset = offset.saturating_add(take as u64);
            bytes_read = bytes_read.saturating_add(take as u64);

            if nl {
                found_nl = true;
                break;
            }
        }

        if !read_any {
            break;
        }

        if found_nl {
            committed_offset = offset;
            if oversized {
                continue;
            }
            if emit_filtered_line(&line_buf, line_start_offset == 0, needles, &mut on_line) {
                lines_emitted += 1;
            }
        } else {
            // 到达 EOF 但缺少换行符：绝不推进 committed_offset！
            if opts.emit_unterminated_eof
                && !oversized
                && emit_filtered_line(&line_buf, line_start_offset == 0, needles, &mut on_line)
            {
                lines_emitted += 1;
            }
            break;
        }
    }

    cursor.file_len = file_len.max(offset);
    cursor.mtime_ts = mtime_ts;
    cursor.mtime_nanos = mtime_nanos;
    cursor.head_hash = new_head_hash;
    cursor.committed_offset = committed_offset;

    Ok(TailReadOutcome {
        committed_offset,
        bytes_read,
        lines_emitted,
        reset_occurred,
        skipped_cold_prefix,
    })
}

fn emit_filtered_line<F>(
    raw: &[u8],
    is_file_start: bool,
    needles: &[&[u8]],
    on_line: &mut F,
) -> bool
where
    F: FnMut(&str),
{
    let mut slice = raw;
    if slice.ends_with(b"\r") {
        slice = &slice[..slice.len() - 1];
    }
    if is_file_start && slice.starts_with(b"\xEF\xBB\xBF") {
        slice = &slice[3..];
    }
    if slice.is_empty() {
        return false;
    }
    if !needles.is_empty() && !needles.iter().any(|n| bytes_contains(slice, n)) {
        return false;
    }
    if let Ok(line_str) = std::str::from_utf8(slice) {
        on_line(line_str);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, SystemTime};

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pawkit-jsonl-tail-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn half_line_eof_does_not_commit_offset_until_newline_arrives() {
        let dir = TempDirGuard::new("half-line");
        let path = dir.0.join("live.jsonl");
        let line1 = "{\"seq\":1}\n";
        let half2 = "{\"seq\":2,\"msg\":\"hel";
        let rest2 = "lo\"}\n";

        std::fs::write(&path, format!("{line1}{half2}")).unwrap();

        let mut cursor = TailCursor::default();
        let mut lines = Vec::new();
        let out1 = tail_jsonl_incremental(&path, &mut cursor, TailOptions::default(), &[], |l| {
            lines.push(l.to_owned());
        })
        .unwrap();

        assert_eq!(lines, vec!["{\"seq\":1}"]);
        assert_eq!(out1.committed_offset, line1.len() as u64);
        assert_eq!(cursor.committed_offset, line1.len() as u64);
        assert!(!out1.reset_occurred);

        // 补齐半行与换行符后应精准发出一次完整第二行并提交偏移
        {
            let mut f = OpenOptions::new().append(true).open(&path).unwrap();
            f.write_all(rest2.as_bytes()).unwrap();
            f.flush().unwrap();
        }
        lines.clear();
        let out2 = tail_jsonl_incremental(&path, &mut cursor, TailOptions::default(), &[], |l| {
            lines.push(l.to_owned());
        })
        .unwrap();

        assert_eq!(lines, vec!["{\"seq\":2,\"msg\":\"hello\"}"]);
        let full_len = (line1.len() + half2.len() + rest2.len()) as u64;
        assert_eq!(out2.committed_offset, full_len);
        assert_eq!(cursor.committed_offset, full_len);
        assert!(!out2.reset_occurred);

        // 再次调用未变更文件命中零打开快速路径
        lines.clear();
        let out3 = tail_jsonl_incremental(&path, &mut cursor, TailOptions::default(), &[], |l| {
            lines.push(l.to_owned());
        })
        .unwrap();
        assert!(lines.is_empty());
        assert_eq!(out3.bytes_read, 0);
    }

    #[test]
    fn emit_unterminated_eof_speculatively_emits_without_advancing_offset() {
        let dir = TempDirGuard::new("unterminated");
        let path = dir.0.join("index.jsonl");
        std::fs::write(&path, "{\"id\":\"a\"}\n{\"id\":\"b\"}").unwrap();

        let mut cursor = TailCursor::default();
        let opts = TailOptions {
            emit_unterminated_eof: true,
            ..Default::default()
        };
        let mut lines = Vec::new();
        let out = tail_jsonl_incremental(&path, &mut cursor, opts, &[], |l| {
            lines.push(l.to_owned());
        })
        .unwrap();

        assert_eq!(lines, vec!["{\"id\":\"a\"}", "{\"id\":\"b\"}"]);
        assert_eq!(out.committed_offset, "{\"id\":\"a\"}\n".len() as u64);
        assert_eq!(cursor.committed_offset, "{\"id\":\"a\"}\n".len() as u64);
    }

    #[test]
    fn truncation_and_same_length_header_overwrite_reset_cursor() {
        let dir = TempDirGuard::new("reset");
        let path = dir.0.join("session.jsonl");
        let v1 = "{\"id\":\"alpha-0001\",\"step\":1}\n{\"id\":\"alpha-0001\",\"step\":2}\n";
        std::fs::write(&path, v1).unwrap();

        let mut cursor = TailCursor::default();
        let mut lines = Vec::new();
        let out1 = tail_jsonl_incremental(&path, &mut cursor, TailOptions::default(), &[], |l| {
            lines.push(l.to_owned());
        })
        .unwrap();
        assert_eq!(lines.len(), 2);
        assert!(!out1.reset_occurred);

        // 1. 等长覆盖但首部内容变更（显式推进 mtime 避免同一时钟滴答命中快速路径）
        let v2 = "{\"id\":\"bravo-9999\",\"step\":1}\n{\"id\":\"bravo-9999\",\"step\":2}\n";
        assert_eq!(v1.len(), v2.len());
        {
            let mut f = File::create(&path).unwrap();
            f.write_all(v2.as_bytes()).unwrap();
            f.set_modified(SystemTime::now() + Duration::from_secs(2))
                .unwrap();
        }
        lines.clear();
        let out2 = tail_jsonl_incremental(&path, &mut cursor, TailOptions::default(), &[], |l| {
            lines.push(l.to_owned());
        })
        .unwrap();
        assert!(out2.reset_occurred);
        assert_eq!(
            lines,
            vec![
                "{\"id\":\"bravo-9999\",\"step\":1}",
                "{\"id\":\"bravo-9999\",\"step\":2}"
            ]
        );

        // 2. 截断为更短文件
        let v3 = "{\"id\":\"short\"}\n";
        std::fs::write(&path, v3).unwrap();
        lines.clear();
        let out3 = tail_jsonl_incremental(&path, &mut cursor, TailOptions::default(), &[], |l| {
            lines.push(l.to_owned());
        })
        .unwrap();
        assert!(out3.reset_occurred);
        assert_eq!(lines, vec!["{\"id\":\"short\"}"]);
        assert_eq!(cursor.committed_offset, v3.len() as u64);
    }

    #[test]
    fn cold_tail_window_skips_multi_megabyte_prefix_cleanly() {
        let dir = TempDirGuard::new("cold-tail");
        let path = dir.0.join("huge.jsonl");
        {
            let mut f = File::create(&path).unwrap();
            writeln!(f, "{{\"type\":\"session_meta\",\"id\":\"huge-1\"}}").unwrap();
            let filler = format!("{{\"type\":\"noise\",\"pad\":\"{}\"}}\n", "x".repeat(4000));
            // 写入约 4 MiB 的前序噪声行
            for _ in 0..1024 {
                f.write_all(filler.as_bytes()).unwrap();
            }
            writeln!(f, "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\"}}}}")
                .unwrap();
            writeln!(f, "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\"}}}}")
                .unwrap();
        }
        let file_len = std::fs::metadata(&path).unwrap().len();
        assert!(file_len > 3 * 1024 * 1024);

        let mut cursor = TailCursor::default();
        let opts = TailOptions {
            max_line_bytes: 1024 * 1024,
            cold_tail_window_bytes: Some(64 * 1024),
            emit_unterminated_eof: false,
        };
        let mut matched = Vec::new();
        let out = tail_jsonl_incremental(&path, &mut cursor, opts, &[b"event_msg"], |l| {
            matched.push(l.to_owned());
        })
        .unwrap();

        assert!(out.skipped_cold_prefix);
        assert!(out.bytes_read <= 64 * 1024);
        assert_eq!(out.committed_offset, file_len);
        assert_eq!(matched.len(), 2);
        assert!(matched[0].contains("task_started"));
        assert!(matched[1].contains("task_complete"));
    }

    #[test]
    fn read_first_line_handles_large_32kib_header_bom_crlf_and_cap() {
        let dir = TempDirGuard::new("first-line");
        let path = dir.0.join("meta.jsonl");
        let big_inst = "A".repeat(36 * 1024);
        let content = format!(
            "\u{feff}{{\"type\":\"session_meta\",\"base_instructions\":\"{big_inst}\"}}\r\n{{\"type\":\"event_msg\"}}\r\n"
        );
        std::fs::write(&path, content.as_bytes()).unwrap();

        let line = read_first_line(&path, 512 * 1024).unwrap().unwrap();
        assert!(line.starts_with("{\"type\":\"session_meta\""));
        assert!(line.ends_with("\"}"));
        assert!(!line.contains('\r'));
        assert!(line.len() > 36 * 1024);

        // 上限小于首行长度时安全返回 None
        assert_eq!(read_first_line(&path, 8 * 1024).unwrap(), None);

        // 无换行符 EOF 单行也可正常读取
        let single = dir.0.join("single.jsonl");
        std::fs::write(&single, "\u{feff}{\"only\":1}").unwrap();
        assert_eq!(
            read_first_line(&single, 1024).unwrap().as_deref(),
            Some("{\"only\":1}")
        );
    }

    #[test]
    fn crlf_bom_and_oversized_lines_are_handled_cleanly() {
        let dir = TempDirGuard::new("crlf-oversized");
        let path = dir.0.join("mix.jsonl");
        {
            let mut f = File::create(&path).unwrap();
            f.write_all(b"\xEF\xBB\xBF{\"k\":1,\"hit\":true}\r\n").unwrap();
            f.write_all(b"{\"hit\":true,\"huge\":\"").unwrap();
            f.write_all(&vec![b'Z'; 4096]).unwrap();
            f.write_all(b"\"}\r\n").unwrap();
            f.write_all(b"{\"k\":2,\"miss\":true}\r\n").unwrap();
            f.write_all(b"{\"k\":3,\"hit\":true}\r\n").unwrap();
        }

        let mut cursor = TailCursor::default();
        let opts = TailOptions {
            max_line_bytes: 512,
            cold_tail_window_bytes: None,
            emit_unterminated_eof: false,
        };
        let mut got = Vec::new();
        let out = tail_jsonl_incremental(&path, &mut cursor, opts, &[b"hit"], |l| {
            got.push(l.to_owned());
        })
        .unwrap();

        assert_eq!(got, vec!["{\"k\":1,\"hit\":true}", "{\"k\":3,\"hit\":true}"]);
        assert_eq!(out.lines_emitted, 2);
        assert_eq!(out.committed_offset, std::fs::metadata(&path).unwrap().len());

        let fp = read_file_fingerprint(&path).unwrap();
        assert_eq!(fp.file_len, out.committed_offset);
        assert_eq!(fp.head_hash, cursor.head_hash);
    }
}
