//! 宿主角色包目录、官方扩展角色按需下载（SHA-256 校验 + 加固纯 Rust ZIP 解压）、
//! 安全删除与后台加载任务。

use crate::config::{config_dir, Settings};
use crate::shell::resources::{PETPACK_LOAD, PETPACK_SCAN};
use eframe::egui;
use flate2::read::DeflateDecoder;
use pawkit_pet::petpack::{
    self, discover_packs, load_pack_atlas, load_petpack_from_dir, InstalledPetPack, LoadedPetPack,
};
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 单个角色包压缩包允许下载/解压的最大体积（32 MiB）。
const MAX_PETPACK_ZIP_BYTES: u64 = 32 * 1024 * 1024;
/// 单个角色包 ZIP 允许包含的最大条目数。
const MAX_PETPACK_ZIP_ENTRIES: usize = 512;
/// 单个角色包解压后允许写入的最大总字节数（64 MiB，防止 zip bomb）。
const MAX_PETPACK_UNCOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;
/// 下载流式读取缓冲区大小（32 KiB）。
const DOWNLOAD_CHUNK_BYTES: usize = 32 * 1024;

const ZIP_SIG_EOCD: u32 = 0x0605_4b50;
const ZIP_SIG_CENTRAL_DIR: u32 = 0x0201_4b50;
const ZIP_SIG_LOCAL_FILE: u32 = 0x0403_4b50;

const PHASE_DOWNLOADING: u8 = 0;
const PHASE_VERIFYING: u8 = 1;

static PETPACK_STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

/// 官方按需下载角色包静态目录条目（零网络探测，仅在用户主动点击下载时触发网络请求）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemotePetPackEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub breed: &'static str,
    pub description: &'static str,
    pub dir_name: &'static str,
    pub file_name: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub download_url: &'static str,
}

/// 官方扩展角色目录（内置固定 SHA-256 指纹与包体大小）。
pub const OFFICIAL_DOWNLOADABLE_PETPACKS: &[RemotePetPackEntry] = &[
    RemotePetPackEntry {
        id: "siamese-seal-point",
        name: "暹罗猫",
        breed: "奶油海豹重点色短毛猫",
        description: "奶油色短毛、海豹重点色与灰蓝眼睛，含日常、办公与贴边素材",
        dir_name: "siamese-seal-point.petpack",
        file_name: "siamese-seal-point.pawpet.zip",
        size_bytes: 4_169_297,
        sha256: "ce8114963279cad926e627a71de27bcefb7790235a03ba446b314671ec1c5d68",
        download_url: "https://github.com/ToddHu621/pawkit/releases/download/petpacks-v1/siamese-seal-point.pawpet.zip",
    },
    RemotePetPackEntry {
        id: "shiba-light-tan",
        name: "柴犬",
        breed: "浅茶棕柴犬",
        description: "浅茶棕柴犬，含日常动作、专属办公素材与贴边探头",
        dir_name: "shiba-light-tan.petpack",
        file_name: "shiba-light-tan.pawpet.zip",
        size_bytes: 4_816_726,
        sha256: "15bac142a6546d1b74678af0323e6b6e469edf5a87899b1917da7ecb9d6eec3c",
        download_url: "https://github.com/ToddHu621/pawkit/releases/download/petpacks-v1/shiba-light-tan.pawpet.zip",
    },
];

/// 用户角色包存放根目录：`%APPDATA%\Pawkit\petpacks`
pub fn user_petpacks_dir() -> PathBuf {
    config_dir().join("petpacks")
}

/// 扫描本机可选角色包（`%APPDATA%\Pawkit\petpacks` + 程序旁 `petpacks`）。
pub fn discover_installed_packs() -> Vec<InstalledPetPack> {
    discover_packs(pack_search_roots())
}

fn pack_search_roots() -> Vec<PathBuf> {
    let mut search_roots = vec![user_petpacks_dir()];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            search_roots.push(dir.join("petpacks"));
        }
    }
    search_roots
}

pub(crate) struct InstalledPetPackList {
    packs: Vec<InstalledPetPack>,
    next_scan: Instant,
    pending: Option<Receiver<Vec<InstalledPetPack>>>,
}

impl Default for InstalledPetPackList {
    fn default() -> Self {
        Self {
            packs: Vec::new(),
            next_scan: Instant::now(),
            pending: None,
        }
    }
}

impl InstalledPetPackList {
    const REFRESH: Duration = Duration::from_secs(5);

    pub(crate) fn refresh_when_visible(&mut self, ctx: &egui::Context) -> &[InstalledPetPack] {
        let now = Instant::now();
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(packs) => {
                    self.packs = packs;
                    self.pending = None;
                    self.next_scan = now + Self::REFRESH;
                }
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.next_scan = now + Self::REFRESH;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none() && now >= self.next_scan {
            let (tx, rx) = mpsc::channel();
            let roots = pack_search_roots();
            let wake = ctx.clone();
            let viewport = ctx.viewport_id();
            if PETPACK_SCAN
                .spawn(move || {
                    let _ = tx.send(discover_packs(roots));
                    wake.request_repaint_of(viewport);
                    wake.request_repaint_of(egui::ViewportId::ROOT);
                })
                .is_some()
            {
                self.pending = Some(rx);
            } else {
                self.next_scan = now + Duration::from_millis(250);
            }
        }
        if self.pending.is_none() {
            ctx.request_repaint_after(self.next_scan.saturating_duration_since(now));
        }
        &self.packs
    }
}

#[derive(Default)]
pub(crate) struct PetPackLoader {
    requested: Option<String>,
    loading: Option<(String, Receiver<Result<LoadedPetPack, String>>)>,
}

impl PetPackLoader {
    pub(crate) fn request(&mut self, dir: String, ctx: &egui::Context) {
        self.requested = Some(dir);
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    pub(crate) fn poll(&mut self, ctx: &egui::Context) -> Option<Result<LoadedPetPack, String>> {
        if let Some((dir, worker)) = &self.loading {
            let loaded = match worker.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("角色包读取中断".into()),
            };
            let requested_same = self.requested.as_ref() == Some(dir);
            self.loading = None;
            if requested_same {
                self.requested = None;
                return Some(loaded);
            }
        }

        let dir = self.requested.as_ref()?;
        let Some(permit) = PETPACK_LOAD.acquire() else {
            ctx.request_repaint_after_for(Duration::from_millis(50), egui::ViewportId::ROOT);
            return None;
        };
        let (tx, rx) = mpsc::channel();
        let worker_dir = dir.clone();
        let wake = ctx.clone();
        let worker = std::thread::Builder::new()
            .name(PETPACK_LOAD.name.into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let result = load_pack_atlas(worker_dir);
                drop(permit);
                let _ = tx.send(result);
                wake.request_repaint_of(egui::ViewportId::ROOT);
            });
        if let Err(err) = worker {
            self.requested = None;
            return Some(Err(format!("无法启动角色包读取：{err}")));
        }
        self.loading = Some((dir.clone(), rx));
        None
    }
}

/// 在用户角色包目录中导出包含当前宠物档案的清单模板。
pub fn export_manifest_template(settings: &Settings) -> Result<PathBuf, String> {
    petpack::export_manifest_template(&user_petpacks_dir(), &settings.profile)
}

// ==================== 纯 Rust FIPS 180-4 SHA-256 ====================

const SHA256_H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4,
    0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe,
    0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f,
    0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc,
    0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
    0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116,
    0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
    0xc671_78f2,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (slot, chunk) in w[..16].iter_mut().zip(block.chunks_exact(4)) {
        *slot = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (&k, &wi) in SHA256_K.iter().zip(w.iter()) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(k)
            .wrapping_add(wi);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

/// 标准 FIPS 180-4 SHA-256，返回 64 位小写十六进制摘要。
pub(crate) fn sha256_hex(data: &[u8]) -> String {
    let mut state = SHA256_H0;
    let mut chunks = data.chunks_exact(64);
    for chunk in chunks.by_ref() {
        let block: &[u8; 64] = chunk.try_into().expect("chunks_exact(64)");
        sha256_compress(&mut state, block);
    }
    let rem = chunks.remainder();
    let mut final_block = [0u8; 64];
    final_block[..rem.len()].copy_from_slice(rem);
    final_block[rem.len()] = 0x80;
    if rem.len() >= 56 {
        sha256_compress(&mut state, &final_block);
        final_block = [0u8; 64];
    }
    let bit_len = (data.len() as u64).wrapping_mul(8);
    final_block[56..64].copy_from_slice(&bit_len.to_be_bytes());
    sha256_compress(&mut state, &final_block);

    let mut out = String::with_capacity(64);
    for word in state {
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

// ==================== 加固纯 Rust ZIP 解压与原子暂存安装 ====================

struct DirCleanupGuard(PathBuf);

impl Drop for DirCleanupGuard {
    fn drop(&mut self) {
        remove_path_best_effort(&self.0);
    }
}

fn remove_path_best_effort(path: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_dir() && !meta.file_type().is_symlink() {
            let _ = std::fs::remove_dir_all(path);
        } else {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let end = offset.checked_add(2).ok_or("ZIP 偏移溢出")?;
    let slice = bytes.get(offset..end).ok_or("ZIP 数据意外截断")?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let end = offset.checked_add(4).ok_or("ZIP 偏移溢出")?;
    let slice = bytes.get(offset..end).ok_or("ZIP 数据意外截断")?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn validate_expected_dir_name(expected_dir_name: &str) -> Result<(), String> {
    let trimmed = expected_dir_name.trim();
    if trimmed.is_empty()
        || trimmed != expected_dir_name
        || !trimmed.to_ascii_lowercase().ends_with(".petpack")
        || trimmed.len() <= ".petpack".len()
        || trimmed.contains(['/', '\\', ':', '\0'])
        || trimmed == "."
        || trimmed == ".."
    {
        return Err(format!("非法角色包目标目录名：{expected_dir_name}"));
    }
    Ok(())
}

fn validate_zip_entry_path<'a>(
    raw_name: &'a str,
    expected_dir_name: &str,
) -> Result<(Vec<&'a str>, bool), String> {
    if raw_name.is_empty() {
        return Err("角色包压缩包包含空路径条目".into());
    }
    if raw_name.contains('\0')
        || raw_name.contains('\\')
        || raw_name.starts_with('/')
        || raw_name.contains(':')
    {
        return Err(format!(
            "角色包压缩包包含非法路径（禁止反斜杠、绝对路径、盘符或空字符）：{raw_name}"
        ));
    }
    let is_dir = raw_name.ends_with('/');
    let trimmed = raw_name.strip_suffix('/').unwrap_or(raw_name);
    if trimmed.is_empty() {
        return Err(format!("角色包压缩包路径无效：{raw_name}"));
    }
    let segments: Vec<&str> = trimmed.split('/').collect();
    for seg in &segments {
        if seg.is_empty() || *seg == "." || *seg == ".." {
            return Err(format!(
                "角色包压缩包包含越界或非法路径段：{raw_name}"
            ));
        }
    }
    if segments[0] != expected_dir_name {
        return Err(format!(
            "角色包条目越界（必须位于 `{expected_dir_name}/` 目录内）：{raw_name}"
        ));
    }
    if !is_dir && segments.len() < 2 {
        return Err(format!(
            "角色包文件条目必须位于 `{expected_dir_name}/` 目录内：{raw_name}"
        ));
    }
    Ok((segments, is_dir))
}

fn find_zip_eocd(zip_bytes: &[u8]) -> Result<usize, String> {
    if zip_bytes.len() < 22 {
        return Err("角色包压缩包格式无效（文件过短）".into());
    }
    let max_start = zip_bytes.len() - 22;
    let min_start = zip_bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    for pos in (min_start..=max_start).rev() {
        if read_u32_le(zip_bytes, pos)? == ZIP_SIG_EOCD {
            let comment_len = usize::from(read_u16_le(zip_bytes, pos + 20)?);
            if pos.checked_add(22).and_then(|v| v.checked_add(comment_len)) == Some(zip_bytes.len())
            {
                return Ok(pos);
            }
        }
    }
    Err("角色包压缩包格式无效（未找到 ZIP 目录尾）".into())
}

/// 加固纯 Rust ZIP 解压器：
/// - 校验 EOCD / Central Directory / Local File Header
/// - 仅支持 Store(0) 与 Deflate(8)，拒绝加密条目与符号链接
/// - 逐文件验证 CRC-32 与解压体积上限（防止 zip bomb）
/// - 严格防护 Zip Slip，所有文件必须落在 `{expected_dir_name}/...` 内
/// - 先解压至 `.staging-*` 暂存目录并通过 `load_petpack_from_dir` 校验后再原子切入
pub(crate) fn extract_petpack_zip_safely(
    zip_bytes: &[u8],
    dest_root: &Path,
    expected_dir_name: &str,
) -> Result<PathBuf, String> {
    validate_expected_dir_name(expected_dir_name)?;
    if zip_bytes.len() as u64 > MAX_PETPACK_ZIP_BYTES {
        return Err(format!(
            "角色包压缩包体积超出安全上限（{} MiB）",
            MAX_PETPACK_ZIP_BYTES / (1024 * 1024)
        ));
    }

    let eocd_pos = find_zip_eocd(zip_bytes)?;
    let disk_num = read_u16_le(zip_bytes, eocd_pos + 4)?;
    let cd_start_disk = read_u16_le(zip_bytes, eocd_pos + 6)?;
    let entries_on_disk = read_u16_le(zip_bytes, eocd_pos + 8)?;
    let total_entries = read_u16_le(zip_bytes, eocd_pos + 10)?;
    let cd_size_u32 = read_u32_le(zip_bytes, eocd_pos + 12)?;
    let cd_offset_u32 = read_u32_le(zip_bytes, eocd_pos + 16)?;

    if disk_num != 0 || cd_start_disk != 0 || entries_on_disk != total_entries {
        return Err("不支持分卷 ZIP 角色包".into());
    }
    if total_entries == u16::MAX || cd_size_u32 == u32::MAX || cd_offset_u32 == u32::MAX {
        return Err("不支持 ZIP64 格式角色包".into());
    }
    let entry_count = usize::from(total_entries);
    if entry_count == 0 {
        return Err("角色包压缩包为空".into());
    }
    if entry_count > MAX_PETPACK_ZIP_ENTRIES {
        return Err(format!(
            "角色包压缩包条目数超出上限（最多 {MAX_PETPACK_ZIP_ENTRIES} 个）"
        ));
    }

    let cd_size = cd_size_u32 as usize;
    let cd_offset = cd_offset_u32 as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or("ZIP 中央目录长度溢出")?;
    if cd_end > eocd_pos {
        return Err("ZIP 中央目录范围越界".into());
    }

    std::fs::create_dir_all(dest_root)
        .map_err(|e| format!("创建角色包根目录失败：{e}"))?;

    let seq = PETPACK_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let staging_root = dest_root.join(format!(
        ".staging-{expected_dir_name}-{}-{seq}",
        std::process::id()
    ));
    remove_path_best_effort(&staging_root);
    std::fs::create_dir_all(&staging_root)
        .map_err(|e| format!("创建角色包暂存目录失败：{e}"))?;
    let _staging_guard = DirCleanupGuard(staging_root.clone());

    let mut cursor = cd_offset;
    let mut total_uncompressed: u64 = 0;
    let mut extracted_files: usize = 0;

    for _ in 0..entry_count {
        let fixed_end = cursor.checked_add(46).ok_or("ZIP 中央目录偏移溢出")?;
        if fixed_end > cd_end {
            return Err("ZIP 中央目录条目被截断".into());
        }
        if read_u32_le(zip_bytes, cursor)? != ZIP_SIG_CENTRAL_DIR {
            return Err("ZIP 中央目录签名校验失败".into());
        }

        let flags = read_u16_le(zip_bytes, cursor + 8)?;
        let method = read_u16_le(zip_bytes, cursor + 10)?;
        let expected_crc = read_u32_le(zip_bytes, cursor + 16)?;
        let comp_size_u32 = read_u32_le(zip_bytes, cursor + 20)?;
        let uncomp_size_u32 = read_u32_le(zip_bytes, cursor + 24)?;
        let name_len = usize::from(read_u16_le(zip_bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16_le(zip_bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16_le(zip_bytes, cursor + 32)?);
        let external_attr = read_u32_le(zip_bytes, cursor + 38)?;
        let local_header_offset = read_u32_le(zip_bytes, cursor + 42)? as usize;

        if comp_size_u32 == u32::MAX || uncomp_size_u32 == u32::MAX {
            return Err("不支持 ZIP64 条目".into());
        }
        let comp_size = comp_size_u32 as usize;
        let uncomp_size = u64::from(uncomp_size_u32);

        let name_end = fixed_end.checked_add(name_len).ok_or("ZIP 文件名长度溢出")?;
        let next_cursor = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or("ZIP 中央目录长度溢出")?;
        if next_cursor > cd_end {
            return Err("ZIP 中央目录变长字段越界".into());
        }
        let raw_name = std::str::from_utf8(&zip_bytes[fixed_end..name_end])
            .map_err(|_| "角色包压缩包包含非 UTF-8 文件名")?;

        if (flags & 0x0041) != 0 {
            return Err(format!("角色包压缩包不支持加密条目：{raw_name}"));
        }
        if method != 0 && method != 8 {
            return Err(format!(
                "角色包压缩包包含不支持的压缩方式 ({method})：{raw_name}"
            ));
        }
        let unix_mode = (external_attr >> 16) & 0o170000;
        if unix_mode == 0o120000 {
            return Err(format!("角色包压缩包禁止包含符号链接：{raw_name}"));
        }

        let (segments, is_dir) = validate_zip_entry_path(raw_name, expected_dir_name)?;

        // 解析并校验对应的 Local File Header
        let lfh_fixed_end = local_header_offset
            .checked_add(30)
            .ok_or("ZIP 本地头偏移溢出")?;
        if lfh_fixed_end > cd_offset {
            return Err(format!("ZIP 本地文件头越界：{raw_name}"));
        }
        if read_u32_le(zip_bytes, local_header_offset)? != ZIP_SIG_LOCAL_FILE {
            return Err(format!("ZIP 本地文件头签名无效：{raw_name}"));
        }
        let lfh_flags = read_u16_le(zip_bytes, local_header_offset + 6)?;
        let lfh_method = read_u16_le(zip_bytes, local_header_offset + 8)?;
        if (lfh_flags & 0x0041) != 0 || lfh_method != method {
            return Err(format!("ZIP 本地文件头与中央目录不一致：{raw_name}"));
        }
        let lfh_name_len = usize::from(read_u16_le(zip_bytes, local_header_offset + 26)?);
        let lfh_extra_len = usize::from(read_u16_le(zip_bytes, local_header_offset + 28)?);
        let lfh_name_end = lfh_fixed_end
            .checked_add(lfh_name_len)
            .ok_or("ZIP 本地头文件名长度溢出")?;
        let data_start = lfh_name_end
            .checked_add(lfh_extra_len)
            .ok_or("ZIP 本地头扩展字段溢出")?;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or("ZIP 条目数据长度溢出")?;
        if data_end > cd_offset {
            return Err(format!("ZIP 条目数据区越界：{raw_name}"));
        }
        if &zip_bytes[lfh_fixed_end..lfh_name_end] != raw_name.as_bytes() {
            return Err(format!("ZIP 本地头文件名与中央目录不匹配：{raw_name}"));
        }

        let mut target_path = staging_root.clone();
        for seg in segments {
            target_path.push(seg);
        }

        if is_dir {
            if comp_size != 0 || uncomp_size != 0 {
                return Err(format!("角色包目录条目包含异常数据：{raw_name}"));
            }
            std::fs::create_dir_all(&target_path)
                .map_err(|e| format!("创建角色包子目录失败：{e}"))?;
        } else {
            let remaining_budget =
                MAX_PETPACK_UNCOMPRESSED_BYTES.saturating_sub(total_uncompressed);
            if uncomp_size > remaining_budget {
                return Err(format!(
                    "角色包解压体积超出安全上限（{} MiB）",
                    MAX_PETPACK_UNCOMPRESSED_BYTES / (1024 * 1024)
                ));
            }
            let comp_slice = &zip_bytes[data_start..data_end];
            let decoded: Vec<u8>;
            let file_bytes: &[u8] = match method {
                0 => {
                    if comp_slice.len() as u64 != uncomp_size {
                        return Err(format!("角色包 Store 条目长度不一致：{raw_name}"));
                    }
                    comp_slice
                }
                8 => {
                    let decoder = DeflateDecoder::new(comp_slice);
                    let cap = usize::try_from(uncomp_size.min(1024 * 1024)).unwrap_or(0);
                    let mut buf = Vec::with_capacity(cap);
                    decoder
                        .take(remaining_budget.saturating_add(1))
                        .read_to_end(&mut buf)
                        .map_err(|e| format!("解压角色包条目 {raw_name} 失败：{e}"))?;
                    if buf.len() as u64 > remaining_budget {
                        return Err(format!(
                            "角色包解压体积超出安全上限（{} MiB）",
                            MAX_PETPACK_UNCOMPRESSED_BYTES / (1024 * 1024)
                        ));
                    }
                    if buf.len() as u64 != uncomp_size {
                        return Err(format!("角色包条目解压大小与声明不符：{raw_name}"));
                    }
                    decoded = buf;
                    &decoded
                }
                _ => unreachable!("已前置过滤仅允许 Store(0) 与 Deflate(8)"),
            };

            let actual_crc = crc32fast::hash(file_bytes);
            if actual_crc != expected_crc {
                return Err(format!("角色包文件 CRC-32 校验失败：{raw_name}"));
            }

            if let Some(parent) = target_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("创建角色包子目录失败：{e}"))?;
            }
            std::fs::write(&target_path, file_bytes)
                .map_err(|e| format!("写入角色包文件失败：{e}"))?;
            total_uncompressed = total_uncompressed.saturating_add(file_bytes.len() as u64);
            extracted_files += 1;
        }

        cursor = next_cursor;
    }

    if extracted_files == 0 {
        return Err("角色包压缩包未包含任何文件".into());
    }

    let staged_pack_dir = staging_root.join(expected_dir_name);
    load_petpack_from_dir(&staged_pack_dir)
        .map_err(|e| format!("角色包完整性校验未通过：{e}"))?;

    let final_dir = dest_root.join(expected_dir_name);
    let mut backup_dir: Option<PathBuf> = None;
    if std::fs::symlink_metadata(&final_dir).is_ok() {
        let backup = dest_root.join(format!(
            ".old-{expected_dir_name}-{}-{seq}",
            std::process::id()
        ));
        remove_path_best_effort(&backup);
        std::fs::rename(&final_dir, &backup)
            .map_err(|e| format!("暂移旧角色包目录失败：{e}"))?;
        backup_dir = Some(backup);
    }

    if let Err(rename_err) = std::fs::rename(&staged_pack_dir, &final_dir) {
        if let Some(backup) = &backup_dir {
            let _ = std::fs::rename(backup, &final_dir);
        }
        return Err(format!("安装角色包目录失败：{rename_err}"));
    }

    if let Some(backup) = &backup_dir {
        remove_path_best_effort(backup);
    }
    Ok(final_dir)
}

// ==================== 安全删除用户扩展角色包 ====================

fn validate_removable_petpack_in(user_root: &Path, pack_dir: &Path) -> Result<PathBuf, String> {
    let meta = std::fs::symlink_metadata(pack_dir)
        .map_err(|e| format!("未找到待删除的角色包目录：{e}"))?;
    if meta.file_type().is_symlink() {
        return Err("不允许删除符号链接角色包".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return Err("不允许删除符号链接或目录联接角色包".into());
        }
    }
    if !meta.file_type().is_dir() {
        return Err("目标路径不是有效的角色包目录".into());
    }
    let dir_name = pack_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("角色包目录名称无效")?;
    if dir_name.len() <= ".petpack".len()
        || !dir_name.to_ascii_lowercase().ends_with(".petpack")
    {
        return Err("仅允许删除 `.petpack` 扩展角色目录".into());
    }
    let parent = pack_dir.parent().ok_or("角色包路径缺少父目录")?;
    let canon_root =
        std::fs::canonicalize(user_root).map_err(|_| "用户角色包目录尚未创建".to_string())?;
    let canon_parent =
        std::fs::canonicalize(parent).map_err(|_| "无法定位角色包所属目录".to_string())?;
    if canon_parent != canon_root {
        return Err("仅允许删除用户目录中的按需下载角色包，内置或随包角色不可删除".into());
    }
    let canon_pack =
        std::fs::canonicalize(pack_dir).map_err(|_| "无法解析角色包规范路径".to_string())?;
    if canon_pack.parent() != Some(canon_root.as_path()) {
        return Err("角色包路径越界，已拒绝删除".into());
    }
    Ok(canon_pack)
}

/// 判断给定角色包路径是否属于用户目录内可安全删除的 `.petpack` 扩展角色。
pub(crate) fn is_removable_user_petpack(pack_dir: &Path) -> bool {
    validate_removable_petpack_in(&user_petpacks_dir(), pack_dir).is_ok()
}

/// 安全删除用户角色包目录中的单个扩展角色（内置角色与程序旁自带角色受保护）。
pub(crate) fn remove_user_petpack(pack_dir: &Path) -> Result<(), String> {
    let verified = validate_removable_petpack_in(&user_petpacks_dir(), pack_dir)?;
    std::fs::remove_dir_all(&verified).map_err(|e| format!("删除角色包目录失败：{e}"))
}

// ==================== 后台非阻塞下载管理器 ====================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PetPackDownloadProgress {
    Downloading { received: u64, total: u64 },
    VerifyingAndExtracting,
}

#[derive(Clone, Debug)]
pub(crate) enum PetPackDownloadOutcome {
    Ok {
        #[allow(dead_code)]
        id: &'static str,
        name: &'static str,
        #[allow(dead_code)]
        installed_dir: PathBuf,
    },
    Err {
        #[allow(dead_code)]
        id: &'static str,
        name: &'static str,
        error: String,
    },
}

struct DownloadProgressTracker {
    received: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    phase: Arc<AtomicU8>,
    wake: Option<(egui::Context, egui::ViewportId)>,
}

impl DownloadProgressTracker {
    fn new(initial_total: u64, wake: Option<(egui::Context, egui::ViewportId)>) -> Self {
        Self {
            received: Arc::new(AtomicU64::new(0)),
            total: Arc::new(AtomicU64::new(initial_total)),
            phase: Arc::new(AtomicU8::new(PHASE_DOWNLOADING)),
            wake,
        }
    }

    fn notify(&self) {
        if let Some((ctx, viewport)) = &self.wake {
            ctx.request_repaint();
            ctx.request_repaint_of(*viewport);
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    fn set_received(&self, bytes: u64) {
        self.received.store(bytes, Ordering::Release);
        self.notify();
    }

    fn set_total(&self, bytes: u64) {
        self.total.store(bytes, Ordering::Release);
        self.notify();
    }

    fn enter_verifying(&self) {
        self.phase.store(PHASE_VERIFYING, Ordering::Release);
        self.notify();
    }
}

struct ActivePetPackDownload {
    id: &'static str,
    name: &'static str,
    received: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    phase: Arc<AtomicU8>,
    rx: Receiver<Result<PathBuf, String>>,
}

#[derive(Default)]
pub(crate) struct PetPackDownloadManager {
    active: Option<ActivePetPackDownload>,
}

impl PetPackDownloadManager {
    pub(crate) fn start_download(&mut self, entry: &'static RemotePetPackEntry, ctx: &egui::Context) {
        if self.active.is_some() {
            return;
        }
        let wake_ctx = ctx.clone();
        let viewport = ctx.viewport_id();
        let tracker = DownloadProgressTracker::new(entry.size_bytes, Some((wake_ctx, viewport)));
        let received = Arc::clone(&tracker.received);
        let total = Arc::clone(&tracker.total);
        let phase = Arc::clone(&tracker.phase);
        let (tx, rx) = mpsc::channel();
        let dest_root = user_petpacks_dir();
        let env_base = std::env::var("PAWKIT_PETPACK_BASE_URL").ok();

        let worker = std::thread::Builder::new()
            .name("pawkit-petpack-download".into())
            .spawn(move || {
                let spec = DownloadSpec {
                    dir_name: entry.dir_name,
                    file_name: entry.file_name,
                    size_bytes: entry.size_bytes,
                    sha256: entry.sha256,
                    download_url: entry.download_url,
                };
                let result = download_and_install_spec(
                    &spec,
                    env_base.as_deref(),
                    &dest_root,
                    Some(&tracker),
                );
                let _ = tx.send(result);
                tracker.notify();
            });

        match worker {
            Ok(_) => {
                self.active = Some(ActivePetPackDownload {
                    id: entry.id,
                    name: entry.name,
                    received,
                    total,
                    phase,
                    rx,
                });
                ctx.request_repaint();
            }
            Err(err) => {
                let (err_tx, err_rx) = mpsc::channel();
                let _ = err_tx.send(Err(format!("无法启动下载线程：{err}")));
                self.active = Some(ActivePetPackDownload {
                    id: entry.id,
                    name: entry.name,
                    received,
                    total,
                    phase,
                    rx: err_rx,
                });
            }
        }
    }

    pub(crate) fn poll(&mut self, ctx: &egui::Context) -> Option<PetPackDownloadOutcome> {
        let active = self.active.as_ref()?;
        match active.rx.try_recv() {
            Ok(result) => {
                let finished = self.active.take().expect("active download present");
                ctx.request_repaint();
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                Some(match result {
                    Ok(installed_dir) => PetPackDownloadOutcome::Ok {
                        id: finished.id,
                        name: finished.name,
                        installed_dir,
                    },
                    Err(error) => PetPackDownloadOutcome::Err {
                        id: finished.id,
                        name: finished.name,
                        error,
                    },
                })
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(120));
                None
            }
            Err(TryRecvError::Disconnected) => {
                let finished = self.active.take().expect("active download present");
                Some(PetPackDownloadOutcome::Err {
                    id: finished.id,
                    name: finished.name,
                    error: "角色包下载线程异常中断".into(),
                })
            }
        }
    }

    pub(crate) fn progress_for(&self, id: &str) -> Option<PetPackDownloadProgress> {
        let active = self.active.as_ref()?;
        if active.id != id {
            return None;
        }
        if active.phase.load(Ordering::Acquire) == PHASE_VERIFYING {
            Some(PetPackDownloadProgress::VerifyingAndExtracting)
        } else {
            Some(PetPackDownloadProgress::Downloading {
                received: active.received.load(Ordering::Acquire),
                total: active.total.load(Ordering::Acquire),
            })
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.active.is_some()
    }
}

struct DownloadSpec<'a> {
    dir_name: &'a str,
    file_name: &'a str,
    size_bytes: u64,
    sha256: &'a str,
    download_url: &'a str,
}

fn resolve_download_url_from(
    download_url: &str,
    file_name: &str,
    env_base: Option<&str>,
) -> (String, bool) {
    if let Some(trimmed) = env_base
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty())
    {
        return (format!("{trimmed}/{file_name}"), true);
    }
    (download_url.to_string(), false)
}

fn is_loopback_url(url: &str) -> bool {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or("");
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

fn build_petpack_download_agents(url: &str, allow_http: bool) -> Vec<ureq::Agent> {
    let direct = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .https_only(!allow_http)
        .timeout_connect(Duration::from_secs(12))
        .timeout_read(Duration::from_secs(45))
        .redirects(5)
        .build();
    if is_loopback_url(url) {
        return vec![direct];
    }
    let proxy_agent = pawkit_core::net::system_proxy_url()
        .and_then(|u| ureq::Proxy::new(&u).ok())
        .map(|proxy| {
            ureq::AgentBuilder::new()
                .try_proxy_from_env(false)
                .https_only(!allow_http)
                .timeout_connect(Duration::from_secs(12))
                .timeout_read(Duration::from_secs(45))
                .redirects(5)
                .proxy(proxy)
                .build()
        });
    match proxy_agent {
        Some(p) => vec![p, direct],
        None => vec![direct],
    }
}

fn fetch_petpack_bytes_http(
    url: &str,
    allow_http: bool,
    expected_size: u64,
    tracker: Option<&DownloadProgressTracker>,
) -> Result<Vec<u8>, String> {
    let agents = build_petpack_download_agents(url, allow_http);
    let mut last_err = String::from("未能连接到角色包服务器");

    for agent in agents {
        if let Some(t) = tracker {
            t.set_received(0);
        }
        let resp = match agent.get(url).set("User-Agent", "Pawkit-Desktop").call() {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, _)) => {
                last_err = format!("服务器返回 HTTP {code}");
                continue;
            }
            Err(ureq::Error::Transport(transport)) => {
                last_err = format!("网络连接失败：{transport}");
                continue;
            }
        };

        if let Some(cl) = resp
            .header("Content-Length")
            .and_then(|v| v.trim().parse::<u64>().ok())
        {
            if cl > MAX_PETPACK_ZIP_BYTES {
                return Err(format!(
                    "远端角色包体积超过安全上限（{} MiB）",
                    MAX_PETPACK_ZIP_BYTES / (1024 * 1024)
                ));
            }
            if let Some(t) = tracker.filter(|_| cl > 0) {
                t.set_total(cl);
            }
        }

        let initial_cap = usize::try_from(expected_size.min(MAX_PETPACK_ZIP_BYTES)).unwrap_or(0);
        let mut bytes = Vec::with_capacity(initial_cap);
        let mut reader = resp.into_reader();
        let mut buf = [0u8; DOWNLOAD_CHUNK_BYTES];
        let mut read_failed: Option<String> = None;

        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let next_len = (bytes.len() as u64).saturating_add(n as u64);
                    if next_len > MAX_PETPACK_ZIP_BYTES {
                        return Err(format!(
                            "下载数据超出安全上限（{} MiB）",
                            MAX_PETPACK_ZIP_BYTES / (1024 * 1024)
                        ));
                    }
                    bytes.extend_from_slice(&buf[..n]);
                    if let Some(t) = tracker {
                        t.set_received(bytes.len() as u64);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    read_failed = Some(format!("读取网络数据中断：{e}"));
                    break;
                }
            }
        }

        if let Some(err) = read_failed {
            last_err = err;
            continue;
        }
        return Ok(bytes);
    }

    Err(last_err)
}

fn read_local_prebuilt_petpack(
    file_name: &str,
    tracker: Option<&DownloadProgressTracker>,
) -> Option<Result<Vec<u8>, String>> {
    let local_path = std::env::current_dir()
        .ok()?
        .join("dist")
        .join("petpacks")
        .join(file_name);
    if !local_path.is_file() {
        return None;
    }
    let file = match std::fs::File::open(&local_path) {
        Ok(f) => f,
        Err(e) => return Some(Err(format!("读取本地预构建角色包失败：{e}"))),
    };
    let mut bytes = Vec::new();
    if let Err(e) = file
        .take(MAX_PETPACK_ZIP_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
    {
        return Some(Err(format!("读取本地预构建角色包失败：{e}")));
    }
    if bytes.len() as u64 > MAX_PETPACK_ZIP_BYTES {
        return Some(Err(format!(
            "本地预构建角色包体积超出安全上限（{} MiB）",
            MAX_PETPACK_ZIP_BYTES / (1024 * 1024)
        )));
    }
    if let Some(t) = tracker {
        let len = bytes.len() as u64;
        t.set_total(len);
        t.set_received(len);
    }
    Some(Ok(bytes))
}

fn download_and_install_spec(
    spec: &DownloadSpec<'_>,
    env_base: Option<&str>,
    dest_root: &Path,
    tracker: Option<&DownloadProgressTracker>,
) -> Result<PathBuf, String> {
    let (url, has_base_override) =
        resolve_download_url_from(spec.download_url, spec.file_name, env_base);

    let zip_bytes = match fetch_petpack_bytes_http(&url, has_base_override, spec.size_bytes, tracker)
    {
        Ok(bytes) => bytes,
        Err(http_err) if !has_base_override => {
            match read_local_prebuilt_petpack(spec.file_name, tracker) {
                Some(local_res) => local_res?,
                None => return Err(http_err),
            }
        }
        Err(http_err) => return Err(http_err),
    };

    if let Some(t) = tracker {
        t.enter_verifying();
    }

    let actual_sha = sha256_hex(&zip_bytes);
    if !actual_sha.eq_ignore_ascii_case(spec.sha256) {
        let expected_prefix = spec.sha256.get(..12).unwrap_or(spec.sha256);
        let actual_prefix = actual_sha.get(..12).unwrap_or(&actual_sha);
        return Err(format!(
            "安装包 SHA-256 完整性校验失败（预期 {expected_prefix}…，实际 {actual_prefix}…）"
        ));
    }

    extract_petpack_zip_safely(&zip_bytes, dest_root, spec.dir_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use pawkit_pet::petpack::{PetPackManifest, MANIFEST_FILE};
    use std::io::Write;
    use std::net::TcpListener;

    struct TestZipEntry<'a> {
        name: &'a str,
        data: &'a [u8],
        deflate: bool,
        crc_override: Option<u32>,
        external_attr: u32,
    }

    fn build_test_zip(entries: &[TestZipEntry<'_>]) -> Vec<u8> {
        let mut archive = Vec::new();
        let mut central_dir = Vec::new();

        for entry in entries {
            let local_offset = archive.len() as u32;
            let crc = entry
                .crc_override
                .unwrap_or_else(|| crc32fast::hash(entry.data));
            let (method, comp_bytes): (u16, Vec<u8>) = if entry.deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(entry.data).expect("deflate write");
                (8, enc.finish().expect("deflate finish"))
            } else {
                (0, entry.data.to_vec())
            };
            let name_bytes = entry.name.as_bytes();

            // Local File Header
            archive.extend_from_slice(&ZIP_SIG_LOCAL_FILE.to_le_bytes());
            archive.extend_from_slice(&20u16.to_le_bytes()); // version needed
            archive.extend_from_slice(&0u16.to_le_bytes()); // flags
            archive.extend_from_slice(&method.to_le_bytes());
            archive.extend_from_slice(&0u16.to_le_bytes()); // mod time
            archive.extend_from_slice(&0u16.to_le_bytes()); // mod date
            archive.extend_from_slice(&crc.to_le_bytes());
            archive.extend_from_slice(&(comp_bytes.len() as u32).to_le_bytes());
            archive.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
            archive.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            archive.extend_from_slice(&0u16.to_le_bytes()); // extra len
            archive.extend_from_slice(name_bytes);
            archive.extend_from_slice(&comp_bytes);

            // Central Directory Header
            central_dir.extend_from_slice(&ZIP_SIG_CENTRAL_DIR.to_le_bytes());
            central_dir.extend_from_slice(&((3u16 << 8) | 20u16).to_le_bytes()); // Unix + 2.0
            central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // flags
            central_dir.extend_from_slice(&method.to_le_bytes());
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // mod time
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // mod date
            central_dir.extend_from_slice(&crc.to_le_bytes());
            central_dir.extend_from_slice(&(comp_bytes.len() as u32).to_le_bytes());
            central_dir.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
            central_dir.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra len
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment len
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk start
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal attr
            central_dir.extend_from_slice(&entry.external_attr.to_le_bytes());
            central_dir.extend_from_slice(&local_offset.to_le_bytes());
            central_dir.extend_from_slice(name_bytes);
        }

        let cd_offset = archive.len() as u32;
        let cd_size = central_dir.len() as u32;
        let count = entries.len() as u16;
        archive.extend_from_slice(&central_dir);

        // End of Central Directory
        archive.extend_from_slice(&ZIP_SIG_EOCD.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes()); // disk num
        archive.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
        archive.extend_from_slice(&count.to_le_bytes());
        archive.extend_from_slice(&count.to_le_bytes());
        archive.extend_from_slice(&cd_size.to_le_bytes());
        archive.extend_from_slice(&cd_offset.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes()); // comment len
        archive
    }

    fn build_valid_petpack_zip(dir_name: &str, id: &str, name: &str) -> Vec<u8> {
        let manifest = PetPackManifest {
            id: id.into(),
            profile: pawkit_core::PetProfile {
                name: name.into(),
                breed: "测试品种".into(),
                ..pawkit_core::PetProfile::default()
            },
            ..PetPackManifest::default()
        };
        let manifest_bytes = serde_json::to_vec_pretty(&manifest).expect("serialize manifest");
        let manifest_path = format!("{dir_name}/{MANIFEST_FILE}");
        let key_path = format!("{dir_name}/keys/idle.png");
        let props_path = format!("{dir_name}/props.png");

        build_test_zip(&[
            TestZipEntry {
                name: &manifest_path,
                data: &manifest_bytes,
                deflate: true,
                crc_override: None,
                external_attr: 0o100644 << 16,
            },
            TestZipEntry {
                name: &key_path,
                data: b"PNG-STORE-FRAME",
                deflate: false,
                crc_override: None,
                external_attr: 0o100644 << 16,
            },
            TestZipEntry {
                name: &props_path,
                data: b"PNG-DEFLATE-PROPS-PAYLOAD-REPEATED-REPEATED",
                deflate: true,
                crc_override: None,
                external_attr: 0o100644 << 16,
            },
        ])
    }

    fn spawn_single_http_response(body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        let addr = listener.local_addr().expect("local_addr");
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") && req.len() < 8192 {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn extract_petpack_zip_validates_crc_deflate_and_blocks_zip_slip() {
        let base = std::env::temp_dir().join(format!(
            "pawkit-petpack-zip-test-{}-{}",
            std::process::id(),
            PETPACK_STAGE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        remove_path_best_effort(&base);
        let _guard = DirCleanupGuard(base.clone());

        let dir_name = "zip-test.petpack";
        let valid_zip = build_valid_petpack_zip(dir_name, "zip-test", "测试猫");
        let installed =
            extract_petpack_zip_safely(&valid_zip, &base, dir_name).expect("valid zip extracts");
        assert_eq!(installed, base.join(dir_name));
        assert_eq!(
            std::fs::read(installed.join("keys").join("idle.png")).expect("read store file"),
            b"PNG-STORE-FRAME"
        );
        assert_eq!(
            std::fs::read(installed.join("props.png")).expect("read deflate file"),
            b"PNG-DEFLATE-PROPS-PAYLOAD-REPEATED-REPEATED"
        );
        let (manifest, _) = load_petpack_from_dir(&installed).expect("valid extracted petpack");
        assert_eq!(manifest.id, "zip-test");

        // Zip Slip (`../evil.txt`) 必须被严格拦截且不落盘
        let slip_zip = build_test_zip(&[TestZipEntry {
            name: "../evil.txt",
            data: b"pwned",
            deflate: false,
            crc_override: None,
            external_attr: 0,
        }]);
        assert!(extract_petpack_zip_safely(&slip_zip, &base, dir_name).is_err());
        assert!(!base.join("evil.txt").exists());
        if let Some(parent) = base.parent() {
            assert!(!parent.join("evil.txt").exists());
        }

        // Unix 符号链接条目必须被拒绝
        let symlink_zip = build_test_zip(&[TestZipEntry {
            name: "zip-test.petpack/keys/link.png",
            data: b"/etc/passwd",
            deflate: false,
            crc_override: None,
            external_attr: 0o120777 << 16,
        }]);
        assert!(extract_petpack_zip_safely(&symlink_zip, &base, dir_name).is_err());

        // CRC-32 不匹配必须被拒绝
        let manifest = PetPackManifest {
            id: "bad-crc".into(),
            ..PetPackManifest::default()
        };
        let manifest_bytes = serde_json::to_vec(&manifest).expect("serialize");
        let bad_crc_zip = build_test_zip(&[
            TestZipEntry {
                name: "bad-crc.petpack/pet-manifest.json",
                data: &manifest_bytes,
                deflate: true,
                crc_override: Some(0xDEAD_BEEF),
                external_attr: 0,
            },
            TestZipEntry {
                name: "bad-crc.petpack/keys/idle.png",
                data: b"png",
                deflate: false,
                crc_override: None,
                external_attr: 0,
            },
            TestZipEntry {
                name: "bad-crc.petpack/props.png",
                data: b"png",
                deflate: false,
                crc_override: None,
                external_attr: 0,
            },
        ]);
        let crc_err = extract_petpack_zip_safely(&bad_crc_zip, &base, "bad-crc.petpack")
            .expect_err("bad CRC must fail");
        assert!(crc_err.contains("CRC-32"), "unexpected error: {crc_err}");
        assert!(!base.join("bad-crc.petpack").exists());
    }

    #[test]
    fn download_and_install_petpack_over_local_http_verifies_sha256_and_supports_removal() {
        let (override_url, is_override) = resolve_download_url_from(
            "https://example.invalid/default.zip",
            "local-http-cat.pawpet.zip",
            Some("http://127.0.0.1:8080/mirror/"),
        );
        assert!(is_override);
        assert_eq!(
            override_url,
            "http://127.0.0.1:8080/mirror/local-http-cat.pawpet.zip"
        );

        let dir_name = "local-http-cat.petpack";
        let file_name = "local-http-cat.pawpet.zip";
        let valid_zip = build_valid_petpack_zip(dir_name, "local-http-cat", "本地测试猫");
        let expected_sha = sha256_hex(&valid_zip);

        let user_root = user_petpacks_dir();
        let expected_installed = user_root.join(dir_name);
        remove_path_best_effort(&expected_installed);
        let _cleanup = DirCleanupGuard(expected_installed.clone());

        // 1. 合法 ZIP 经本地 HTTP 下载、校验 SHA-256 并安装到用户角色包目录
        let (base_url, server_handle) = spawn_single_http_response(valid_zip.clone());
        let tracker = DownloadProgressTracker::new(valid_zip.len() as u64, None);
        let spec = DownloadSpec {
            dir_name,
            file_name,
            size_bytes: valid_zip.len() as u64,
            sha256: &expected_sha,
            download_url: "https://example.invalid/unused.zip",
        };
        let installed_dir =
            download_and_install_spec(&spec, Some(&base_url), &user_root, Some(&tracker))
                .expect("local HTTP download and install should succeed");
        server_handle.join().expect("server thread joined");
        assert_eq!(installed_dir, expected_installed);
        assert_eq!(
            tracker.received.load(Ordering::Acquire),
            valid_zip.len() as u64
        );
        assert_eq!(tracker.phase.load(Ordering::Acquire), PHASE_VERIFYING);
        assert!(is_removable_user_petpack(&installed_dir));

        // 2. 非用户目录中的角色包不可被 remove_user_petpack 删除
        let external_root = std::env::temp_dir().join(format!(
            "pawkit-external-bundled-guard-{}",
            std::process::id()
        ));
        let bundled_pack = external_root.join("orange-tabby-real-walk.petpack");
        std::fs::create_dir_all(&bundled_pack).expect("create bundled dir");
        let _ext_guard = DirCleanupGuard(external_root);
        assert!(!is_removable_user_petpack(&bundled_pack));
        assert!(remove_user_petpack(&bundled_pack).is_err());

        // 3. 安全删除已安装的用户角色包
        remove_user_petpack(&installed_dir).expect("remove user petpack should succeed");
        assert!(!installed_dir.exists());

        // 4. 篡改字节必须被 SHA-256 校验拦截且不落盘
        let mut tampered_zip = valid_zip;
        let last = tampered_zip.last_mut().expect("non-empty zip");
        *last ^= 0xFF;
        let (bad_base_url, bad_server) = spawn_single_http_response(tampered_zip);
        let err = download_and_install_spec(&spec, Some(&bad_base_url), &user_root, None)
            .expect_err("tampered download must fail SHA-256 verification");
        bad_server.join().expect("tampered server thread joined");
        assert!(err.contains("SHA-256"), "unexpected error: {err}");
        assert!(!expected_installed.exists());
    }
}
