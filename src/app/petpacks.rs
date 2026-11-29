//! 宿主角色包目录、设置入口与后台加载任务。

use crate::config::{config_dir, Settings};
use crate::shell::resources::{PETPACK_LOAD, PETPACK_SCAN};
use eframe::egui;
use pawkit_pet::petpack::{self, discover_packs, load_pack_atlas, InstalledPetPack, LoadedPetPack};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// 用户角色包存放根目录：`%APPDATA%\Peeko\petpacks`
pub fn user_petpacks_dir() -> PathBuf {
    config_dir().join("petpacks")
}

/// 扫描本机可选角色包（`%APPDATA%\Peeko\petpacks` + 程序旁 `petpacks`）。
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
            if PETPACK_SCAN
                .spawn(move || {
                    let _ = tx.send(discover_packs(roots));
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
