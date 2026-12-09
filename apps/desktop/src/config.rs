//! 配置、宠物档案、养宠护理任务与原子持久化。

mod backup;
mod care_and_routing;
mod daily;
mod migration;
pub mod office_colors;
mod paw;
mod settings;
mod sound;
#[cfg(test)]
mod tests;

pub use backup::{
    backup_current_settings_before_import, export_config_bundle_to_path,
    import_config_bundle_from_bytes, import_config_bundle_from_path, ConfigBackupBundle,
    CONFIG_BACKUP_FORMAT, CONFIG_BACKUP_VERSION, MAX_CONFIG_IMPORT_BYTES,
};
pub use care_and_routing::{
    default_care_tasks, CareTask, DesktopSkinPreset, FoodTracker, PetDisplayMode, ReminderGroup,
    ReminderRoute, ReminderRouting, SettingsTheme,
};
pub(crate) use daily::TodoEdit;
pub use daily::{
    generate_todo_batch_id, generate_todo_id, CompleteTodoOutcome, DailyState,
    ExternalTodoAddOutcome, ExternalTodoBatchItemOutcome, ExternalTodoBatchOutcome,
    ExternalTodoError, ExternalTodoInput, PersistedReminder, PersistedReminderKind,
    PersistedReminderState, TodoDeletionTombstone, TodoItem, TodoListCounts, TodoListItemSummary,
    TodoListPage, TodoOriginKey, UndoBatchOutcome, UndoExternalTodoOutcome, MAX_TODO_BATCH_ITEMS,
};
pub use office_colors::{
    OfficeColorPart, OfficeDeskColors, OfficeKeyboardColors, OfficeMouseColors,
};
pub use paw::{
    CapsuleWidget, PawAnchorMode, PawColor, PawMusicBarMode, PawPreset, PawTab, PawTopShape,
    PawVisibility, PerfCoreDisplayMode, ToolboxConfig,
};
pub use pawkit_core::fs_util::{atomic_write, config_dir};
pub use pawkit_core::pet_types::{
    Activity, AssetPaths, EdgeDock, Personality, PetProfile, SittingAction, BRIDGE_CLIPS,
    OPTIONAL_BRIDGE_CLIPS,
};
pub use settings::{Settings, SETTINGS_SCHEMA_VERSION};
pub use sound::{
    BuiltinSoundPreset, IslandSoundCategories, IslandSoundCategory, IslandSoundConfig,
    IslandSoundSource,
};

#[cfg(test)]
pub(crate) static TEST_DATA_DIR_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) struct TestDataDirGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
    prev: Option<std::ffi::OsString>,
    pub dir: std::path::PathBuf,
}

#[cfg(test)]
impl TestDataDirGuard {
    pub fn new(tag: &str) -> Self {
        let lock = TEST_DATA_DIR_ENV_LOCK
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let prev = std::env::var_os("PEEKO_DATA_DIR");
        let dir = std::env::temp_dir().join(format!(
            "pawkit-unit-data-dir-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PEEKO_DATA_DIR", &dir);
        Self {
            _lock: lock,
            prev,
            dir,
        }
    }
}

#[cfg(test)]
impl Drop for TestDataDirGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(value) => std::env::set_var("PEEKO_DATA_DIR", value),
            None => std::env::remove_var("PEEKO_DATA_DIR"),
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
