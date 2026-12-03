//! 配置、宠物档案、养宠护理任务与原子持久化。

mod backup;
mod care_and_routing;
mod daily;
mod migration;
pub mod office_colors;
mod paw;
mod settings;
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
    generate_todo_id, DailyState, PersistedReminder, PersistedReminderKind,
    PersistedReminderState, TodoItem, TodoPreset,
};
pub use office_colors::{
    OfficeColorPart, OfficeDeskColors, OfficeKeyboardColors, OfficeMouseColors,
};
pub use paw::{
    CapsuleWidget, PawAnchorMode, PawColor, PawMusicBarMode, PawPreset, PawTab, PawTopShape,
    PawVisibility, ToolboxConfig,
};
pub use pawkit_core::fs_util::{atomic_write, config_dir};
pub use pawkit_core::pet_types::{
    Activity, AssetPaths, EdgeDock, Personality, PetProfile, SittingAction, BRIDGE_CLIPS,
    OPTIONAL_BRIDGE_CLIPS,
};
pub use settings::{Settings, SETTINGS_SCHEMA_VERSION};
