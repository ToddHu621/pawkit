//! 零第三方依赖只读 SQLite 封装（Windows 直连系统内置 `winsqlite3.dll`）：
//! - 以 `SQLITE_OPEN_READONLY` + 150ms `busy_timeout` 安全读取外部 AI 工具的 SQLite / WAL 数据库；
//! - `db_fingerprint` 同时采样主库与 `-wal` 元数据 `(len, mtime_ns)`，未变更时零打开直接跳过；
//! - RAII 自动 `sqlite3_finalize` 与 `sqlite3_close`，杜绝句柄或语句泄漏。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 绑定参数类型（借用有效期覆盖单次 `query_rows_params` 执行期）。
#[derive(Clone, Copy, Debug)]
pub enum SqlParam<'a> {
    Int64(i64),
    Text(&'a str),
}

/// 采样主库与同级 `-wal` 文件的 `(db_len, db_mtime_ns, wal_len, wal_mtime_ns)` 元数据指纹。
/// 若主库不存在或非普通文件则返回 `None`。
pub fn db_fingerprint(db_path: &Path) -> Option<(u64, u64, u64, u64)> {
    let db_meta = std::fs::metadata(db_path).ok()?;
    if !db_meta.is_file() {
        return None;
    }
    let db_len = db_meta.len();
    let db_mtime_ns = meta_mtime_ns(&db_meta);

    let wal_path = sibling_with_suffix(db_path, "-wal");
    let (wal_len, wal_mtime_ns) = match std::fs::metadata(&wal_path) {
        Ok(m) if m.is_file() => (m.len(), meta_mtime_ns(&m)),
        _ => (0, 0),
    };
    Some((db_len, db_mtime_ns, wal_len, wal_mtime_ns))
}

fn sibling_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn meta_mtime_ns(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}

#[cfg(windows)]
mod imp {
    use super::SqlParam;
    use std::cell::Cell;
    use std::ffi::{c_char, c_int, c_void, CString};
    use std::path::{Path, PathBuf};
    use std::ptr;

    const SQLITE_OK: c_int = 0;
    const SQLITE_CANTOPEN: c_int = 14;
    const SQLITE_ROW: c_int = 100;
    const SQLITE_DONE: c_int = 101;
    const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;
    const SQLITE_OPEN_URI: c_int = 0x0000_0040;
    #[cfg(test)]
    const SQLITE_OPEN_READWRITE: c_int = 2;
    #[cfg(test)]
    const SQLITE_OPEN_CREATE: c_int = 4;

    const SQLITE_INTEGER: c_int = 1;
    const SQLITE_FLOAT: c_int = 2;
    const SQLITE_TEXT: c_int = 3;
    const SQLITE_NULL: c_int = 5;

    const BUSY_TIMEOUT_MS: c_int = 150;

    #[link(name = "winsqlite3")]
    extern "C" {
        fn sqlite3_open_v2(
            filename: *const c_char,
            pp_db: *mut *mut c_void,
            flags: c_int,
            z_vfs: *const c_char,
        ) -> c_int;
        fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
        fn sqlite3_prepare_v2(
            db: *mut c_void,
            z_sql: *const c_char,
            n_byte: c_int,
            pp_stmt: *mut *mut c_void,
            pz_tail: *mut *const c_char,
        ) -> c_int;
        fn sqlite3_bind_int64(stmt: *mut c_void, idx: c_int, val: i64) -> c_int;
        fn sqlite3_bind_text(
            stmt: *mut c_void,
            idx: c_int,
            val: *const c_char,
            n_bytes: c_int,
            destructor: *const c_void,
        ) -> c_int;
        fn sqlite3_step(stmt: *mut c_void) -> c_int;
        fn sqlite3_column_count(stmt: *mut c_void) -> c_int;
        fn sqlite3_column_type(stmt: *mut c_void, i_col: c_int) -> c_int;
        fn sqlite3_column_text(stmt: *mut c_void, i_col: c_int) -> *const u8;
        fn sqlite3_column_bytes(stmt: *mut c_void, i_col: c_int) -> c_int;
        fn sqlite3_column_int64(stmt: *mut c_void, i_col: c_int) -> i64;
        fn sqlite3_column_double(stmt: *mut c_void, i_col: c_int) -> f64;
        fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
        #[cfg(test)]
        fn sqlite3_exec(
            db: *mut c_void,
            sql: *const c_char,
            callback: Option<
                unsafe extern "C" fn(
                    *mut c_void,
                    c_int,
                    *mut *mut c_char,
                    *mut *mut c_char,
                ) -> c_int,
            >,
            data: *mut c_void,
            errmsg: *mut *mut c_char,
        ) -> c_int;
        #[cfg(test)]
        fn sqlite3_free(ptr: *mut c_void);
    }

    struct StmtGuard(*mut c_void);

    impl Drop for StmtGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = sqlite3_finalize(self.0);
                }
            }
        }
    }

    pub struct SqliteRow<'a> {
        stmt: *mut c_void,
        col_count: c_int,
        _marker: std::marker::PhantomData<&'a ()>,
    }

    impl<'a> SqliteRow<'a> {
        pub fn column_count(&self) -> usize {
            self.col_count.max(0) as usize
        }

        pub fn is_null(&self, idx: usize) -> bool {
            let Ok(i) = c_int::try_from(idx) else {
                return true;
            };
            if i >= self.col_count {
                return true;
            }
            unsafe { sqlite3_column_type(self.stmt, i) == SQLITE_NULL }
        }

        pub fn text(&self, idx: usize) -> Option<String> {
            let i = c_int::try_from(idx).ok()?;
            if i >= self.col_count {
                return None;
            }
            unsafe {
                if sqlite3_column_type(self.stmt, i) == SQLITE_NULL {
                    return None;
                }
                let ptr = sqlite3_column_text(self.stmt, i);
                if ptr.is_null() {
                    return None;
                }
                let len = sqlite3_column_bytes(self.stmt, i);
                if len < 0 {
                    return None;
                }
                let slice = std::slice::from_raw_parts(ptr, len as usize);
                Some(String::from_utf8_lossy(slice).into_owned())
            }
        }

        pub fn int64(&self, idx: usize) -> Option<i64> {
            let i = c_int::try_from(idx).ok()?;
            if i >= self.col_count {
                return None;
            }
            unsafe {
                if sqlite3_column_type(self.stmt, i) == SQLITE_NULL {
                    return None;
                }
                Some(sqlite3_column_int64(self.stmt, i))
            }
        }

        /// 解析可能以 INTEGER / FLOAT / TEXT（Unix 秒/毫秒/RFC3339）存储的 SQLite 时间戳列。
        pub fn timestamp_secs(&self, idx: usize) -> Option<i64> {
            let i = c_int::try_from(idx).ok()?;
            if i >= self.col_count {
                return None;
            }
            unsafe {
                match sqlite3_column_type(self.stmt, i) {
                    SQLITE_NULL => None,
                    SQLITE_INTEGER => {
                        let raw = sqlite3_column_int64(self.stmt, i);
                        crate::model::normalize_unix_ts_i64(raw)
                    }
                    SQLITE_FLOAT => {
                        let raw = sqlite3_column_double(self.stmt, i);
                        if raw.is_finite() && raw > 0.0 {
                            crate::model::normalize_unix_ts_i64(raw as i64)
                        } else {
                            None
                        }
                    }
                    SQLITE_TEXT => self
                        .text(idx)
                        .and_then(|s| crate::model::parse_flexible_timestamp_str(&s)),
                    _ => self
                        .text(idx)
                        .and_then(|s| crate::model::parse_flexible_timestamp_str(&s)),
                }
            }
        }
    }

    pub(super) fn sqlite_immutable_file_uri(path: &Path) -> Option<CString> {
        let raw = path.to_string_lossy();
        let stripped = raw
            .strip_prefix(r"\\?\UNC\")
            .map(|unc| format!("//{unc}"))
            .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_string))
            .unwrap_or_else(|| raw.into_owned());
        let normalized = stripped.replace('\\', "/");
        let mut uri = String::with_capacity(normalized.len() + 32);
        if normalized.starts_with("//") {
            uri.push_str("file:");
        } else if normalized.starts_with('/') {
            uri.push_str("file://");
        } else {
            uri.push_str("file:///");
        }
        for b in normalized.bytes() {
            match b {
                b'%' => uri.push_str("%25"),
                b'?' => uri.push_str("%3f"),
                b'#' => uri.push_str("%23"),
                b' ' => uri.push_str("%20"),
                _ => uri.push(b as char),
            }
        }
        uri.push_str("?mode=ro&immutable=1");
        CString::new(uri.into_bytes()).ok()
    }

    pub(super) fn open_immutable_uri_raw(path: &Path) -> Option<*mut c_void> {
        let c_uri = sqlite_immutable_file_uri(path)?;
        let mut db = ptr::null_mut();
        let rc = unsafe {
            sqlite3_open_v2(
                c_uri.as_ptr(),
                &mut db,
                SQLITE_OPEN_READONLY | SQLITE_OPEN_URI,
                ptr::null(),
            )
        };
        if rc != SQLITE_OK || db.is_null() {
            if !db.is_null() {
                unsafe {
                    let _ = sqlite3_close(db);
                }
            }
            return None;
        }
        unsafe {
            let _ = sqlite3_busy_timeout(db, BUSY_TIMEOUT_MS);
        }
        Some(db)
    }

    pub struct ReadOnlySqlite {
        db: Cell<*mut c_void>,
        path: PathBuf,
        immutable_fallback: Cell<bool>,
    }

    impl ReadOnlySqlite {
        pub fn open(path: &Path) -> Option<Self> {
            if !path.is_file() {
                return None;
            }
            let c_path = CString::new(path.to_string_lossy().as_bytes()).ok()?;
            let mut db = ptr::null_mut();
            let rc = unsafe {
                sqlite3_open_v2(c_path.as_ptr(), &mut db, SQLITE_OPEN_READONLY, ptr::null())
            };
            if rc != SQLITE_OK || db.is_null() {
                if !db.is_null() {
                    unsafe {
                        let _ = sqlite3_close(db);
                    }
                }
                if rc == SQLITE_CANTOPEN {
                    let uri_db = open_immutable_uri_raw(path)?;
                    return Some(Self {
                        db: Cell::new(uri_db),
                        path: path.to_path_buf(),
                        immutable_fallback: Cell::new(true),
                    });
                }
                return None;
            }
            unsafe {
                let _ = sqlite3_busy_timeout(db, BUSY_TIMEOUT_MS);
            }
            Some(Self {
                db: Cell::new(db),
                path: path.to_path_buf(),
                immutable_fallback: Cell::new(false),
            })
        }

        #[cfg(test)]
        pub(super) fn open_immutable(path: &Path) -> Option<Self> {
            if !path.is_file() {
                return None;
            }
            let uri_db = open_immutable_uri_raw(path)?;
            Some(Self {
                db: Cell::new(uri_db),
                path: path.to_path_buf(),
                immutable_fallback: Cell::new(true),
            })
        }

        pub fn query_rows(&self, sql: &str, on_row: impl FnMut(&SqliteRow<'_>)) -> bool {
            self.query_rows_params(sql, &[], on_row)
        }

        pub fn query_rows_params(
            &self,
            sql: &str,
            params: &[SqlParam<'_>],
            mut on_row: impl FnMut(&SqliteRow<'_>),
        ) -> bool {
            let Ok(c_sql) = CString::new(sql.as_bytes()) else {
                return false;
            };
            let mut raw_stmt = ptr::null_mut();
            let mut rc = unsafe {
                sqlite3_prepare_v2(
                    self.db.get(),
                    c_sql.as_ptr(),
                    -1,
                    &mut raw_stmt,
                    ptr::null_mut(),
                )
            };
            // WAL 数据库在无 `-shm` 且目录只读时，`sqlite3_open_v2` 可能延迟到首次 `prepare` 才返回 SQLITE_CANTOPEN；
            // 自动切换至 `file:<path>?mode=ro&immutable=1` (`SQLITE_OPEN_READONLY | SQLITE_OPEN_URI`) 重试。
            if rc == SQLITE_CANTOPEN && !self.immutable_fallback.get() {
                if !raw_stmt.is_null() {
                    unsafe {
                        let _ = sqlite3_finalize(raw_stmt);
                    }
                    raw_stmt = ptr::null_mut();
                }
                if let Some(uri_db) = open_immutable_uri_raw(&self.path) {
                    let old_db = self.db.replace(uri_db);
                    self.immutable_fallback.set(true);
                    if !old_db.is_null() {
                        unsafe {
                            let _ = sqlite3_close(old_db);
                        }
                    }
                    rc = unsafe {
                        sqlite3_prepare_v2(
                            self.db.get(),
                            c_sql.as_ptr(),
                            -1,
                            &mut raw_stmt,
                            ptr::null_mut(),
                        )
                    };
                }
            }
            if rc != SQLITE_OK || raw_stmt.is_null() {
                return false;
            }
            let stmt = StmtGuard(raw_stmt);

            for (pos, param) in params.iter().enumerate() {
                let bind_idx = (pos + 1) as c_int;
                let bind_rc = unsafe {
                    match *param {
                        SqlParam::Int64(v) => sqlite3_bind_int64(stmt.0, bind_idx, v),
                        SqlParam::Text(s) => {
                            let Ok(len) = c_int::try_from(s.len()) else {
                                return false;
                            };
                            // `params` borrows outlive `stmt`, so SQLITE_STATIC (null) is sound.
                            sqlite3_bind_text(
                                stmt.0,
                                bind_idx,
                                s.as_ptr().cast::<c_char>(),
                                len,
                                ptr::null(),
                            )
                        }
                    }
                };
                if bind_rc != SQLITE_OK {
                    return false;
                }
            }

            let col_count = unsafe { sqlite3_column_count(stmt.0) };
            loop {
                let step = unsafe { sqlite3_step(stmt.0) };
                if step == SQLITE_ROW {
                    let row = SqliteRow {
                        stmt: stmt.0,
                        col_count,
                        _marker: std::marker::PhantomData,
                    };
                    on_row(&row);
                } else if step == SQLITE_DONE {
                    return true;
                } else {
                    return false;
                }
            }
        }
    }

    impl Drop for ReadOnlySqlite {
        fn drop(&mut self) {
            let db = self.db.replace(ptr::null_mut());
            if !db.is_null() {
                unsafe {
                    let _ = sqlite3_close(db);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn create_test_db(path: &Path, ddl_and_inserts: &str) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        exec_test_sql(path, ddl_and_inserts)
    }

    #[cfg(test)]
    pub fn exec_test_sql(path: &Path, sql: &str) -> Result<(), String> {
        let c_path = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|e| format!("invalid path: {e}"))?;
        let c_sql = CString::new(sql.as_bytes()).map_err(|e| format!("invalid sql: {e}"))?;
        let mut db = ptr::null_mut();
        let rc = unsafe {
            sqlite3_open_v2(
                c_path.as_ptr(),
                &mut db,
                SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE,
                ptr::null(),
            )
        };
        if rc != SQLITE_OK || db.is_null() {
            if !db.is_null() {
                unsafe {
                    let _ = sqlite3_close(db);
                }
            }
            return Err(format!("sqlite3_open_v2 failed with code {rc}"));
        }
        let mut errmsg = ptr::null_mut();
        let exec_rc = unsafe {
            sqlite3_exec(db, c_sql.as_ptr(), None, ptr::null_mut(), &mut errmsg)
        };
        let err_text = if !errmsg.is_null() {
            let s = unsafe { std::ffi::CStr::from_ptr(errmsg).to_string_lossy().into_owned() };
            unsafe { sqlite3_free(errmsg.cast()) };
            Some(s)
        } else {
            None
        };
        unsafe {
            let _ = sqlite3_close(db);
        }
        if exec_rc != SQLITE_OK {
            return Err(err_text.unwrap_or_else(|| format!("sqlite3_exec failed with {exec_rc}")));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::SqlParam;
    use std::path::Path;

    pub struct SqliteRow<'a>(std::marker::PhantomData<&'a ()>);

    impl<'a> SqliteRow<'a> {
        pub fn column_count(&self) -> usize {
            0
        }
        pub fn is_null(&self, _idx: usize) -> bool {
            true
        }
        pub fn text(&self, _idx: usize) -> Option<String> {
            None
        }
        pub fn int64(&self, _idx: usize) -> Option<i64> {
            None
        }
        pub fn timestamp_secs(&self, _idx: usize) -> Option<i64> {
            None
        }
    }

    pub struct ReadOnlySqlite;

    impl ReadOnlySqlite {
        pub fn open(_path: &Path) -> Option<Self> {
            None
        }
        pub fn query_rows(&self, _sql: &str, _on_row: impl FnMut(&SqliteRow<'_>)) -> bool {
            false
        }
        pub fn query_rows_params(
            &self,
            _sql: &str,
            _params: &[SqlParam<'_>],
            _on_row: impl FnMut(&SqliteRow<'_>),
        ) -> bool {
            false
        }
    }
}

pub use imp::{ReadOnlySqlite, SqliteRow};
#[cfg(all(test, windows))]
pub use imp::{create_test_db, exec_test_sql};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pawkit-sqlite-ro-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(windows)]
    #[test]
    fn readonly_sqlite_queries_rows_params_and_wal_fingerprint() {
        let dir = TempDir::new("basic");
        let db_path = dir.0.join("sample.db");
        create_test_db(
            &db_path,
            "PRAGMA journal_mode=WAL;
             CREATE TABLE items (id TEXT, score INTEGER, ts TEXT);
             INSERT INTO items VALUES ('alpha', 42, '2026-11-30T10:00:00Z');
             INSERT INTO items VALUES ('beta', NULL, '1796000000000');",
        )
        .unwrap();

        let fp1 = db_fingerprint(&db_path).expect("fingerprint should exist");
        assert!(fp1.0 > 0);

        let db = ReadOnlySqlite::open(&db_path).expect("should open readonly");
        let mut rows = Vec::new();
        assert!(db.query_rows(
            "SELECT id, score, ts FROM items ORDER BY id ASC",
            |row| {
                rows.push((row.text(0), row.int64(1), row.timestamp_secs(2)));
            }
        ));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0.as_deref(), Some("alpha"));
        assert_eq!(rows[0].1, Some(42));
        assert!(rows[0].2.is_some());
        assert_eq!(rows[1].0.as_deref(), Some("beta"));
        assert_eq!(rows[1].1, None);
        assert_eq!(rows[1].2, Some(1_796_000_000));

        let mut filtered = Vec::new();
        assert!(db.query_rows_params(
            "SELECT id FROM items WHERE score = ?1 AND id = ?2",
            &[SqlParam::Int64(42), SqlParam::Text("alpha")],
            |row| {
                if let Some(id) = row.text(0) {
                    filtered.push(id);
                }
            }
        ));
        assert_eq!(filtered, vec!["alpha"]);
        drop(db);

        // 模拟 WAL 文件变动 -> 指纹立刻变化
        let wal_path = sibling_with_suffix(&db_path, "-wal");
        std::fs::write(&wal_path, b"wal-bytes").unwrap();
        let fp2 = db_fingerprint(&db_path).unwrap();
        assert_ne!(fp1, fp2);
    }

    #[cfg(windows)]
    #[test]
    fn immutable_uri_fallback_reads_wal_db_without_shm_and_rejects_missing_or_directory() {
        let dir = TempDir::new("immutable #1");
        // Missing file & directory itself must return None without creating any file
        assert!(ReadOnlySqlite::open(&dir.0.join("does_not_exist.db")).is_none());
        assert!(ReadOnlySqlite::open(&dir.0).is_none());

        let sub = dir.0.join("space #dir");
        let db_path = sub.join("wal_no_shm.db");
        create_test_db(
            &db_path,
            "PRAGMA journal_mode=WAL;
             CREATE TABLE notes (k TEXT, v INTEGER);
             INSERT INTO notes VALUES ('immut', 99);
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .unwrap();
        let _ = std::fs::remove_file(sibling_with_suffix(&db_path, "-shm"));
        let _ = std::fs::remove_file(sibling_with_suffix(&db_path, "-wal"));

        // Verify URI builder percent-encodes spaces and '#' and opens via SQLITE_OPEN_READONLY | SQLITE_OPEN_URI
        let uri = imp::sqlite_immutable_file_uri(&db_path).unwrap();
        let uri_str = uri.to_str().unwrap();
        assert!(uri_str.starts_with("file:///"));
        assert!(uri_str.contains("%20"));
        assert!(uri_str.contains("%23"));
        assert!(uri_str.ends_with("?mode=ro&immutable=1"));

        let wrapped = ReadOnlySqlite::open_immutable(&db_path)
            .expect("immutable URI must open WAL DB without -shm");
        let mut got = Vec::new();
        assert!(wrapped.query_rows("SELECT k, v FROM notes", |r| {
            got.push((r.text(0), r.int64(1)));
        }));
        assert_eq!(got, vec![(Some("immut".to_string()), Some(99))]);
        drop(wrapped);
        assert!(
            !sibling_with_suffix(&db_path, "-shm").exists(),
            "immutable=1 URI open must never create a -shm file"
        );
    }
}
