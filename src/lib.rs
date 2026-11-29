
pub use pawkit_core;
pub use pawkit_ext;

pub mod app;
pub mod assist;
pub mod care;
pub mod config;
pub mod shell;
pub mod ui;

pub mod pet {
    pub use pawkit_pet::{behavior, jb6_book, landmarks, office, petting, touch_deform};

    pub mod petpack {
        pub use crate::app::petpacks::{discover_installed_packs, export_manifest_template, user_petpacks_dir};
        pub use pawkit_pet::petpack::{
            load_petpack_from_dir, resolve_active_assets, InstalledPetPack, PetPackManifest,
            MANIFEST_FILE,
        };
    }
}

pub use ui::share_card;
