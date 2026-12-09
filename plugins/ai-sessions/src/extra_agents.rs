//! 多平台扩展 AI 编程助手只读追踪引擎（`ExtraAgentsEngine`）：
//! 1. **OpenCode**（Tier 1 SQLite）：`~/.local/share/opencode/opencode*.db`
//! 2. **Cline & Roo Code**（Tier 1）：CLI `~/.cline/data/db/sessions.db` + IDE 扩展 `ui_messages.json` 尾部 32 KiB
//! 3. **WorkBuddy / CodeBuddy**（Tier 2）：授权文件/目录检测 + `~/.workbuddy` / `~/.codebuddy` 项目 JSONL
//! 4. **Cursor Agent Transcripts**（Tier 2）：`~/.cursor/projects/*/agent-transcripts/*.jsonl` + `<user_query>` 标题提取
//! 5. **Gemini CLI**（Tier 2）：`~/.gemini/tmp/*/chats/session-*.{jsonl,json}` + 重复后缀去重
//! 6. **Windsurf Cascade**（Tier 2）：`~/.windsurf/transcripts/*.jsonl` 明文优先 + `.codeium/windsurf/cascade/*.pb` 生长静默 12s 推断

mod cline;
mod cursor;
mod gemini_cli;
mod opencode;
#[cfg(test)]
mod tests;
mod windsurf;
mod workbuddy;

#[allow(unused_imports)]
pub(crate) use cline::parse_last_json_array_object;
pub(crate) use cursor::extract_cursor_user_query;
pub(crate) use workbuddy::workbuddy_auth_is_active;

use crate::codex::{ScanOutcome, STALE_RUNNING_SECS};
use crate::model::{
    appdata_dir, local_appdata_dir, project_name_from_cwd, user_home_dir, AgentProvider,
    AgentSession, PhaseSource, SessionKey, SessionOrigin, SessionPhase, SessionTransition,
};
use pawkit_core::jsonl_tail::TailCursor;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const LOOKBACK_SECS: i64 = 7 * 86_400;
const FRESH_COMPLETE_FALLBACK_SECS: i64 = 300;
const COLD_TAIL_WINDOW_BYTES: u64 = 512 * 1024;
const MAX_JSONL_LINE_BYTES: usize = 2 * 1024 * 1024;
const MAX_RETAINED_SESSIONS: usize = 96;

const IDE_NAMES: &[&str] = &[
    "Code",
    "Code - Insiders",
    "Cursor",
    "Kiro",
    "Windsurf",
    "Trae",
    "Antigravity IDE",
    "Antigravity",
];
const CLINE_EXT_IDS: &[&str] = &["saoudrizwan.claude-dev", "rooveterinaryinc.roo-cline"];

/// 所有扩展平台的本地根目录配置（生产环境自动发现，单元测试可完全隔离构造）。
#[derive(Clone, Debug, Default)]
pub struct ExtraAgentsRoots {
    pub opencode_dir: Option<PathBuf>,
    pub cline_cli_db: Option<PathBuf>,
    pub cline_ide_task_roots: Vec<PathBuf>,
    pub cline_ide_ext_dirs: Vec<PathBuf>,
    pub cline_appdata_dir: Option<PathBuf>,
    pub workbuddy_auth_file: Option<PathBuf>,
    pub workbuddy_auth_files: Vec<PathBuf>,
    pub workbuddy_roots: Vec<PathBuf>,
    pub cursor_appdata_dir: Option<PathBuf>,
    pub cursor_home_dir: Option<PathBuf>,
    pub gemini_tmp_dir: Option<PathBuf>,
    pub gemini_settings_file: Option<PathBuf>,
    pub windsurf_transcripts_dir: Option<PathBuf>,
    pub windsurf_cascade_dir: Option<PathBuf>,
    pub windsurf_root_dir: Option<PathBuf>,
}

impl ExtraAgentsRoots {
    pub fn discover_default() -> Self {
        let home = user_home_dir();
        let appdata = appdata_dir();
        let local_appdata = local_appdata_dir();

        let opencode_dir = home
            .as_ref()
            .map(|h| h.join(".local").join("share").join("opencode"));
        let cline_cli_db = home
            .as_ref()
            .map(|h| h.join(".cline").join("data").join("db").join("sessions.db"));

        let mut cline_ide_task_roots = Vec::new();
        let mut cline_ide_ext_dirs = Vec::new();
        if let Some(ref ad) = appdata {
            for ide in IDE_NAMES {
                let gs = ad.join(ide).join("User").join("globalStorage");
                if gs.is_dir() {
                    for ext in CLINE_EXT_IDS {
                        let ext_dir = gs.join(ext);
                        if ext_dir.is_dir() {
                            cline_ide_ext_dirs.push(ext_dir.clone());
                        }
                        let tasks = ext_dir.join("tasks");
                        if tasks.is_dir() {
                            cline_ide_task_roots.push(tasks);
                        }
                    }
                }
            }
        }

        let mut workbuddy_auth_files = Vec::new();
        if let Some(ref l) = local_appdata {
            for ext_folder in ["WorkBuddyExtension", "CodeBuddyExtension"] {
                workbuddy_auth_files.push(
                    l.join(ext_folder)
                        .join("Data")
                        .join("Public")
                        .join("auth")
                        .join("workbuddy-desktop-ai.info"),
                );
            }
        }
        let workbuddy_auth_file = workbuddy_auth_files
            .iter()
            .find(|p| workbuddy_auth_is_active(p))
            .cloned()
            .or_else(|| workbuddy_auth_files.first().cloned());

        let mut workbuddy_roots = Vec::new();
        if let Some(ref h) = home {
            workbuddy_roots.push(h.join(".workbuddy"));
            workbuddy_roots.push(h.join(".workbuddy-ai"));
            workbuddy_roots.push(h.join(".codebuddy"));
        }

        let cursor_appdata_dir = appdata.as_ref().map(|a| a.join("Cursor"));
        let cursor_home_dir = home.as_ref().map(|h| h.join(".cursor"));

        let gemini_tmp_dir = home.as_ref().map(|h| h.join(".gemini").join("tmp"));
        let gemini_settings_file = home.as_ref().map(|h| h.join(".gemini").join("settings.json"));

        let windsurf_transcripts_dir = home
            .as_ref()
            .map(|h| h.join(".windsurf").join("transcripts"));
        let windsurf_cascade_dir = home
            .as_ref()
            .map(|h| h.join(".codeium").join("windsurf").join("cascade"));
        let windsurf_root_dir = home.as_ref().map(|h| h.join(".codeium").join("windsurf"));

        Self {
            opencode_dir,
            cline_cli_db,
            cline_ide_task_roots,
            cline_ide_ext_dirs,
            cline_appdata_dir: appdata,
            workbuddy_auth_file,
            workbuddy_auth_files,
            workbuddy_roots,
            cursor_appdata_dir,
            cursor_home_dir,
            gemini_tmp_dir,
            gemini_settings_file,
            windsurf_transcripts_dir,
            windsurf_cascade_dir,
            windsurf_root_dir,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.opencode_dir.is_none()
            && self.cline_cli_db.is_none()
            && self.cline_ide_task_roots.is_empty()
            && self.cline_ide_ext_dirs.is_empty()
            && self.cline_appdata_dir.is_none()
            && self.workbuddy_auth_file.is_none()
            && self.workbuddy_auth_files.is_empty()
            && self.workbuddy_roots.is_empty()
            && self.cursor_appdata_dir.is_none()
            && self.cursor_home_dir.is_none()
            && self.gemini_tmp_dir.is_none()
            && self.gemini_settings_file.is_none()
            && self.windsurf_transcripts_dir.is_none()
            && self.windsurf_cascade_dir.is_none()
            && self.windsurf_root_dir.is_none()
    }

    /// 动态发现所有当前已存在的 Cline / Roo Code IDE `tasks` 目录（支持 Pawkit 启动后首次创建 `tasks\`）。
    pub fn resolved_cline_task_dirs(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut push_unique = |p: PathBuf| {
            if !out.contains(&p) {
                out.push(p);
            }
        };
        for t in &self.cline_ide_task_roots {
            if t.is_dir() {
                push_unique(t.clone());
            }
        }
        for ext_dir in &self.cline_ide_ext_dirs {
            let tasks = ext_dir.join("tasks");
            if tasks.is_dir() {
                push_unique(tasks);
            }
        }
        if let Some(ref ad) = self.cline_appdata_dir {
            for ide in IDE_NAMES {
                let gs = ad.join(ide).join("User").join("globalStorage");
                if gs.is_dir() {
                    for ext in CLINE_EXT_IDS {
                        let tasks = gs.join(ext).join("tasks");
                        if tasks.is_dir() {
                            push_unique(tasks);
                        }
                    }
                }
            }
        }
        out
    }

    fn has_cline_ide_ext_dir(&self) -> bool {
        if self.cline_ide_ext_dirs.iter().any(|d| d.is_dir()) {
            return true;
        }
        if let Some(ref ad) = self.cline_appdata_dir {
            for ide in IDE_NAMES {
                let gs = ad.join(ide).join("User").join("globalStorage");
                if gs.is_dir() {
                    for ext in CLINE_EXT_IDS {
                        if gs.join(ext).is_dir() {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// 收集值得纳入 Win32 `ReadDirectoryChangesW` 的现有/顶层目录列表。
    pub fn watch_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        let mut push_unique = |p: PathBuf| {
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        };
        if let Some(ref p) = self.opencode_dir {
            if p.is_dir() {
                push_unique(p.clone());
            }
        }
        if let Some(ref db) = self.cline_cli_db {
            if let Some(parent) = db.parent().filter(|p| p.is_dir()) {
                push_unique(parent.to_path_buf());
            }
        }
        for t in &self.cline_ide_task_roots {
            if t.is_dir() {
                push_unique(t.clone());
            } else if let Some(parent) = t.parent().filter(|p| p.is_dir()) {
                push_unique(parent.to_path_buf());
            }
        }
        for ext_dir in &self.cline_ide_ext_dirs {
            let tasks = ext_dir.join("tasks");
            if tasks.is_dir() {
                push_unique(tasks);
            } else if ext_dir.is_dir() {
                push_unique(ext_dir.clone());
            }
        }
        if let Some(ref ad) = self.cline_appdata_dir {
            for ide in IDE_NAMES {
                let gs = ad.join(ide).join("User").join("globalStorage");
                if gs.is_dir() {
                    for ext in CLINE_EXT_IDS {
                        let ext_dir = gs.join(ext);
                        let tasks = ext_dir.join("tasks");
                        if tasks.is_dir() {
                            push_unique(tasks);
                        } else if ext_dir.is_dir() {
                            push_unique(ext_dir);
                        }
                    }
                }
            }
        }
        for wb in &self.workbuddy_roots {
            let proj = wb.join("projects");
            if proj.is_dir() {
                push_unique(proj);
            } else if wb.is_dir() {
                push_unique(wb.clone());
            }
        }
        if let Some(ref ch) = self.cursor_home_dir {
            let proj = ch.join("projects");
            if proj.is_dir() {
                push_unique(proj);
            } else if ch.is_dir() {
                push_unique(ch.clone());
            }
        }
        if let Some(ref gt) = self.gemini_tmp_dir {
            if gt.is_dir() {
                push_unique(gt.clone());
            }
        }
        if let Some(ref wt) = self.windsurf_transcripts_dir {
            if wt.is_dir() {
                push_unique(wt.clone());
            }
        }
        if let Some(ref wc) = self.windsurf_cascade_dir {
            if wc.is_dir() {
                push_unique(wc.clone());
            }
        }
        dirs
    }
}

#[derive(Clone, Debug)]
struct JsonlTracker {
    cursor: TailCursor,
    pending_calls: HashSet<String>,
    has_explicit_title: bool,
}

#[derive(Clone, Debug)]
struct PbTrackState {
    last_len: u64,
    last_mtime: (i64, u32),
    active_since_ts: Option<i64>,
    last_growth_ts: i64,
}

/// 实例级多平台扩展引擎。
#[derive(Default)]
pub struct ExtraAgentsEngine {
    sessions: HashMap<SessionKey, AgentSession>,
    was_working: HashSet<SessionKey>,
    detected_providers: Vec<AgentProvider>,
    sqlite_fps: HashMap<PathBuf, (u64, u64, u64, u64)>,
    file_fps: HashMap<PathBuf, (u64, i64, u32)>,
    jsonl_states: HashMap<PathBuf, JsonlTracker>,
    windsurf_pb_states: HashMap<PathBuf, PbTrackState>,
    windsurf_plaintext_ids: HashSet<String>,
}

impl ExtraAgentsEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn detected_providers(&self) -> &[AgentProvider] {
        &self.detected_providers
    }

    pub fn has_any_root(&self) -> bool {
        !self.detected_providers.is_empty()
    }

    pub fn has_running_sessions(&self) -> bool {
        self.sessions
            .values()
            .any(|s| s.phase == SessionPhase::Running)
    }

    pub fn has_pending_quiescence(&self) -> bool {
        self.windsurf_pb_states
            .values()
            .any(|st| st.active_since_ts.is_some())
    }

    pub fn sessions_vec(&self) -> Vec<AgentSession> {
        self.sessions.values().cloned().collect()
    }

    pub fn tick_stale(&mut self, now_ts: i64) -> bool {
        let mut changed = false;
        for sess in self.sessions.values_mut() {
            if sess.phase == SessionPhase::Running
                && now_ts.saturating_sub(sess.updated_at_ts) > STALE_RUNNING_SECS
            {
                sess.phase = SessionPhase::Uncertain;
                sess.is_stale_running = true;
                changed = true;
            }
        }
        changed
    }

    pub fn scan(&mut self, roots: &ExtraAgentsRoots, now_ts: i64, is_cold: bool) -> ScanOutcome {
        let mut out = ScanOutcome::default();
        if roots.is_empty() {
            return out;
        }

        let mut detected = Vec::new();

        // 1. OpenCode (SQLite)
        if let Some(ref dir) = roots.opencode_dir {
            if dir.is_dir() {
                detected.push(AgentProvider::OpenCode);
                self.scan_opencode(dir, now_ts, is_cold, &mut out);
            }
        }

        // 2. Cline & Roo Code (CLI SQLite + IDE Extensions)
        let mut cline_present = roots.has_cline_ide_ext_dir();
        if let Some(ref db_path) = roots.cline_cli_db {
            if db_path.is_file() || db_path.parent().is_some_and(|p| p.is_dir()) {
                cline_present = true;
                if db_path.is_file() {
                    self.scan_cline_cli_db(db_path, now_ts, is_cold, &mut out);
                }
            }
        }
        for tasks_dir in roots.resolved_cline_task_dirs() {
            cline_present = true;
            self.scan_cline_ide_tasks(&tasks_dir, now_ts, is_cold, &mut out);
        }
        if cline_present {
            detected.push(AgentProvider::Cline);
        }

        // 3. WorkBuddy / CodeBuddy
        let wb_present = roots
            .workbuddy_auth_file
            .as_deref()
            .is_some_and(workbuddy_auth_is_active)
            || roots
                .workbuddy_auth_files
                .iter()
                .any(|p| workbuddy_auth_is_active(p))
            || roots.workbuddy_roots.iter().any(|r| r.is_dir());
        if wb_present {
            detected.push(AgentProvider::WorkBuddy);
            self.scan_workbuddy(&roots.workbuddy_roots, now_ts, is_cold, &mut out);
        }

        // 4. Cursor Agent Transcripts
        let cursor_present = roots.cursor_appdata_dir.as_deref().is_some_and(|p| p.is_dir())
            || roots.cursor_home_dir.as_deref().is_some_and(|p| p.is_dir());
        if cursor_present {
            detected.push(AgentProvider::CursorAgent);
            if let Some(ref ch) = roots.cursor_home_dir {
                self.scan_cursor_transcripts(ch, now_ts, is_cold, &mut out);
            }
        }

        // 5. Gemini CLI
        let gemini_present = roots.gemini_tmp_dir.as_deref().is_some_and(|p| p.is_dir())
            || roots
                .gemini_settings_file
                .as_deref()
                .is_some_and(|p| p.is_file());
        if gemini_present {
            detected.push(AgentProvider::GeminiCli);
            if let Some(ref gt) = roots.gemini_tmp_dir {
                self.scan_gemini_cli(gt, now_ts, is_cold, &mut out);
            }
        }

        // 6. Windsurf Cascade
        let windsurf_present = roots.windsurf_root_dir.as_deref().is_some_and(|p| p.is_dir())
            || roots
                .windsurf_transcripts_dir
                .as_deref()
                .is_some_and(|p| p.is_dir())
            || roots
                .windsurf_cascade_dir
                .as_deref()
                .is_some_and(|p| p.is_dir());
        if windsurf_present {
            detected.push(AgentProvider::Windsurf);
            if let Some(ref wt) = roots.windsurf_transcripts_dir {
                if wt.is_dir() {
                    self.scan_windsurf_transcripts(wt, now_ts, is_cold, &mut out);
                }
            }
            if let Some(ref wc) = roots.windsurf_cascade_dir {
                if wc.is_dir() {
                    self.scan_windsurf_pb(wc, now_ts, is_cold, &mut out);
                }
            }
        }

        if self.detected_providers != detected {
            self.detected_providers = detected;
            out.state_changed = true;
        }

        if self.tick_stale(now_ts) {
            out.state_changed = true;
            out.phase_changed = true;
        }
        if self.prune_bounded(now_ts) {
            out.state_changed = true;
        }

        out
    }

    // -------------------------------------------------------------------------
    // Shared Upsert & Bounded Prune
    // -------------------------------------------------------------------------
    fn upsert_session(
        &mut self,
        args: UpsertArgs,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let project_name = project_name_from_cwd(args.cwd.as_deref());
        let fallback_title = if !project_name.is_empty() {
            project_name.clone()
        } else {
            let short: String = args.key.thread_id.chars().take(8).collect();
            format!("{} · {short}", args.key.provider.label())
        };
        let sess = self.sessions.entry(args.key.clone()).or_insert_with(|| {
            out.state_changed = true;
            AgentSession {
                key: args.key.clone(),
                origin: args.origin,
                title: args.title.clone().unwrap_or_else(|| fallback_title.clone()),
                cwd: args.cwd.clone(),
                project_name: project_name.clone(),
                phase: SessionPhase::Uncertain,
                phase_source: PhaseSource::Rollout,
                blocked_reason: None,
                active_turn_id: None,
                started_at_ts: args.started_ts,
                updated_at_ts: args.updated_ts,
                can_jump: false,
                is_stale_running: false,
            }
        });

        let was_working_before = self.was_working.contains(&args.key);
        if matches!(args.phase, SessionPhase::Running | SessionPhase::Blocked) {
            self.was_working.insert(args.key.clone());
        } else if matches!(args.phase, SessionPhase::Completed | SessionPhase::Aborted) {
            self.was_working.remove(&args.key);
        }

        let prev_phase = sess.phase;
        let prev_stale = sess.is_stale_running;
        let prev_updated = sess.updated_at_ts;
        let prev_reason = sess.blocked_reason.clone();
        let prev_title = sess.title.clone();

        let completed_from_work = !is_cold
            && args.phase == SessionPhase::Completed
            && (matches!(prev_phase, SessionPhase::Running | SessionPhase::Blocked)
                || was_working_before);
        let effective_updated_ts = if completed_from_work && was_working_before && prev_stale {
            args.updated_ts.max(now_ts)
        } else {
            args.updated_ts
        };

        if let Some(t) = args.title.filter(|s| !s.trim().is_empty()) {
            sess.title = t;
        }
        if let Some(c) = args.cwd.filter(|s| !s.trim().is_empty()) {
            sess.project_name = project_name_from_cwd(Some(&c));
            sess.cwd = Some(c);
        }
        sess.phase = args.phase;
        sess.blocked_reason = if args.phase == SessionPhase::Blocked {
            args.blocked_reason
        } else {
            None
        };
        sess.is_stale_running = false;
        if effective_updated_ts > sess.updated_at_ts {
            sess.updated_at_ts = effective_updated_ts;
        }

        let phase_changed = sess.phase != prev_phase || sess.is_stale_running != prev_stale;
        let changed = phase_changed
            || sess.updated_at_ts != prev_updated
            || sess.blocked_reason != prev_reason
            || sess.title != prev_title;
        if phase_changed {
            out.phase_changed = true;
        }
        if changed {
            out.state_changed = true;
        }

        if is_cold {
            return;
        }
        let fresh_uncertain_complete = prev_phase == SessionPhase::Uncertain
            && now_ts.saturating_sub(effective_updated_ts) <= FRESH_COMPLETE_FALLBACK_SECS;
        let notify_complete =
            (completed_from_work || fresh_uncertain_complete) && args.phase == SessionPhase::Completed;
        let notify_blocked =
            prev_phase != SessionPhase::Blocked && args.phase == SessionPhase::Blocked;
        let explicit_notice = args.notice.as_ref().is_some_and(|n| {
            n.has_identity()
                || n.kind == crate::notice::SessionNoticeKind::Resolved
                || (phase_changed && args.phase == SessionPhase::Aborted)
        });
        if notify_complete || notify_blocked || explicit_notice {
            out.transitions.push(SessionTransition::observe(sess, prev_phase, effective_updated_ts, args.notice));
        }
    }

    fn prune_bounded(&mut self, now_ts: i64) -> bool {
        let cutoff_ts = now_ts.saturating_sub(LOOKBACK_SECS);
        let before = self.sessions.len();
        self.sessions.retain(|_, s| {
            matches!(s.phase, SessionPhase::Running | SessionPhase::Blocked)
                || s.updated_at_ts >= cutoff_ts
        });
        let mut changed = self.sessions.len() != before;
        if self.sessions.len() > MAX_RETAINED_SESSIONS {
            let mut ranked: Vec<(u8, i64, SessionKey)> = self
                .sessions
                .iter()
                .map(|(k, s)| {
                    let pri = match s.phase {
                        SessionPhase::Blocked => 0u8,
                        SessionPhase::Running => 1u8,
                        _ => 2u8,
                    };
                    (pri, s.updated_at_ts, k.clone())
                })
                .collect();
            ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
            for (_, _, evict) in ranked.into_iter().skip(MAX_RETAINED_SESSIONS) {
                self.sessions.remove(&evict);
            }
            changed = true;
        }
        self.was_working.retain(|k| self.sessions.contains_key(k));
        changed
    }
}

struct UpsertArgs {
    key: SessionKey,
    origin: SessionOrigin,
    title: Option<String>,
    cwd: Option<String>,
    phase: SessionPhase,
    blocked_reason: Option<String>,
    notice: Option<crate::notice::SessionNotice>,
    started_ts: i64,
    updated_ts: i64,
}

fn extract_generic_text(v: &Value) -> Option<String> {
    let content = v
        .pointer("/message/content")
        .or_else(|| v.get("content"))
        .or_else(|| v.get("text"))?;
    if let Some(s) = content.as_str() {
        return Some(s.to_string());
    }
    if let Some(arr) = content.as_array() {
        for item in arr {
            if let Some(t) = item.get("text").and_then(|x| x.as_str()) {
                if !t.trim().is_empty() {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

fn file_fp_tuple(path: &Path) -> Option<(u64, i64, u32)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let (ts, ns) = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs() as i64, d.subsec_nanos()))
        .unwrap_or((0, 0));
    Some((meta.len(), ts, ns))
}

fn walk_jsonl_files(
    dir: &Path,
    cutoff_ts: i64,
    max_depth: usize,
    cap: usize,
    out: &mut Vec<(PathBuf, i64, u32)>,
) {
    fn inner(
        dir: &Path,
        cutoff_ts: i64,
        depth: usize,
        max_depth: usize,
        cap: usize,
        out: &mut Vec<(PathBuf, i64, u32)>,
    ) {
        if depth >= max_depth || out.len() >= cap {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            if out.len() >= cap {
                break;
            }
            if entry.file_type().ok().is_some_and(|ft| ft.is_symlink()) {
                continue;
            }
            let p = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                inner(&p, cutoff_ts, depth + 1, max_depth, cap, out);
            } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                let (ts, ns) = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| (d.as_secs() as i64, d.subsec_nanos()))
                    .unwrap_or((0, 0));
                if ts >= cutoff_ts {
                    out.push((p, ts, ns));
                }
            }
        }
    }
    inner(dir, cutoff_ts, 0, max_depth, cap, out);
}
