use crate::config::Settings;
use crate::pet::jb6_book::{CroppedProp, FRAME_BYTES, FRAME_SIZE};
use crate::pet::office::{OfficeAssets, BOW_STEPS};
use crate::pet::touch_deform::AlphaMask128;
use crate::ui::motion::smoothstep;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::path::Path;

#[derive(Clone, Copy, Debug)]
enum OfficeCharacter {
    Jinbao,
    Tabby,
}

impl OfficeCharacter {
    pub(crate) fn from_settings(settings: &Settings) -> Option<Self> {
        let pack = settings.active_petpack_dir.trim();
        if pack.is_empty() {
            Some(Self::Jinbao)
        } else if Path::new(pack).file_stem().and_then(|name| name.to_str()) == Some("orange-tabby-real-walk")
            || (settings.profile.name == "橘虎斑" && settings.profile.breed == "实拍步态短毛猫")
        {
            Some(Self::Tabby)
        } else {
            None
        }
    }

    pub(crate) fn face_u(self) -> f32 {
        let x = match self { Self::Jinbao => 119.0, Self::Tabby => 142.0 };
        x / FRAME_SIZE as f32
    }

    pub(crate) fn last_visible_row(self) -> usize {
        match self { Self::Jinbao => 72, Self::Tabby => 84 }
    }

    pub(crate) fn eyes(self, step: usize) -> [[f32; 2]; 2] {
        let (seated, lowered) = match self {
            Self::Jinbao => ([[110.03, 100.80], [127.68, 100.80]], [[110.49, 112.35], [128.80, 112.35]]),
            Self::Tabby => ([[133.0, 142.0], [151.0, 148.0]], [[133.43, 149.13], [151.31, 152.82]]),
        };
        let t = step as f32 / BOW_STEPS as f32;
        std::array::from_fn(|eye| {
            std::array::from_fn(|axis| egui::lerp(seated[eye][axis]..=lowered[eye][axis], t))
        })
    }

    fn strip(self) -> &'static [u8] {
        match self {
            Self::Jinbao => include_bytes!("../../../../../resources/office-poses/jinbao-office-bow-strip.png"),
            Self::Tabby => include_bytes!("../../../../../resources/office-poses/tabby-office-bow-strip.png"),
        }
    }
}

pub(crate) struct OfficeBowFrame {
    pub texture: TextureHandle,
    pub mask: AlphaMask128,
    pub eyes: [[f32; 2]; 2],
}

pub(crate) struct OfficeBow {
    pub face_u: f32,
    pub last_visible_row: usize,
    pub upright_eyes: [[f32; 2]; 2],
    pub upright: Option<OfficeBowFrame>,
    frames: Vec<OfficeBowFrame>,
}

impl OfficeBow {
    pub(crate) fn load(
        ctx: &egui::Context,
        custom: Option<&OfficeAssets>,
        settings: &Settings,
    ) -> Option<Self> {
        if let Some(custom) = custom {
            return Some(Self {
                upright: None,
                face_u: custom.face_u,
                last_visible_row: custom.last_visible_row,
                upright_eyes: custom.upright_eyes,
                frames: Self::upload_frames(ctx, &custom.strip, custom.bow_eyes, "pack")?,
            });
        }
        let character = OfficeCharacter::from_settings(settings)?;
        let strip = image::load_from_memory_with_format(character.strip(), image::ImageFormat::Png).ok()?.into_rgba8();
        let eyes = std::array::from_fn(|index| character.eyes(index + 1));
        Some(Self {
            upright: if matches!(character, OfficeCharacter::Jinbao) {
                let art = image::load_from_memory(include_bytes!("../../../../../resources/office-poses/jinbao-office-upright.png")).ok()?.into_rgba8();
                Some(Self::upload_frame(ctx, art, character.eyes(0), "office-jinbao-upright")?)
            } else { None },
            face_u: character.face_u(),
            last_visible_row: character.last_visible_row(),
            upright_eyes: character.eyes(0),
            frames: Self::upload_frames(ctx, &strip, eyes, &format!("{character:?}"))?,
        })
    }

    fn upload_frames(
        ctx: &egui::Context,
        strip: &image::RgbaImage,
        eyes: [[[f32; 2]; 2]; BOW_STEPS],
        label: &str,
    ) -> Option<Vec<OfficeBowFrame>> {
        let tile = FRAME_SIZE as u32;
        if strip.dimensions() != (tile * BOW_STEPS as u32, tile) {
            return None;
        }

        let mut frames = Vec::with_capacity(BOW_STEPS);
        for (index, eyes) in eyes.into_iter().enumerate() {
            let image = image::imageops::crop_imm(strip, tile * index as u32, 0, tile, tile).to_image();
            frames.push(Self::upload_frame(ctx, image, eyes, &format!("office-head-{label}-{index}"))?);
        }
        Some(frames)
    }

    fn upload_frame(ctx: &egui::Context, image: image::RgbaImage, eyes: [[f32; 2]; 2], label: &str) -> Option<OfficeBowFrame> {
        let art = CroppedProp::from_rgba(image);
        let pixels: &[u8; FRAME_BYTES] = art.rgba_premul.as_slice().try_into().ok()?;
        Some(OfficeBowFrame {
            texture: ctx.load_texture(label, ColorImage::from_rgba_premultiplied([FRAME_SIZE; 2], pixels), TextureOptions::LINEAR),
            mask: AlphaMask128::from_rgba_256(pixels, 92),
            eyes,
        })
    }

    pub(crate) fn frame(&self, progress: f32) -> Option<&OfficeBowFrame> {
        let step = (BOW_STEPS as f32 * smoothstep(progress.clamp(0.0, 1.0))).round() as usize;
        step.checked_sub(1).and_then(|index| self.frames.get(index))
    }
}
