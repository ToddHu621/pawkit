use super::jb6_book::FRAME_SIZE;
use image::{codecs::png::PngDecoder, DynamicImage, ImageDecoder, RgbaImage};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Component, Path, PathBuf};

pub const BOW_STEPS: usize = 8;

pub type Eyes = [[f32; 2]; 2];

#[derive(Clone, Copy, Deserialize)]
pub struct PawSample {
    pub origin: [usize; 2],
    pub size: [usize; 2],
    // 左右轮廓以裁框内横坐标计，从腕部到爪尖等距采样六行。
    pub edges: [(f32, f32); 6],
}

impl PawSample {
    fn valid(self) -> bool {
        let fits_canvas = self.origin.into_iter().zip(self.size).all(|(start, len)| {
            len >= 2 && start.checked_add(len).is_some_and(|end| end <= FRAME_SIZE)
        });
        fits_canvas && self.edges.into_iter().all(|(left, right)| {
            0.0 <= left && left < right && right <= self.size[0] as f32
        })
    }
}

#[derive(Deserialize)]
struct BowFrame {
    eyes: Eyes,
}

#[derive(Deserialize)]
struct OfficeManifest {
    bow_file: String,
    #[serde(default)]
    scene_scale: Option<f32>,
    face_anchor_x: f32,
    neck_cutoff_y: usize,
    upright_eyes: Eyes,
    frames: [BowFrame; BOW_STEPS],
    paws: [PawSample; 2],
}

pub struct OfficeAssets {
    pub strip: RgbaImage,
    pub scene_scale: f32,
    pub face_u: f32,
    pub last_visible_row: usize,
    pub upright_eyes: Eyes,
    pub bow_eyes: [Eyes; BOW_STEPS],
    pub paws: [PawSample; 2],
}

impl OfficeAssets {
    pub fn load(path: &Path) -> Option<Self> {
        let file = BufReader::new(File::open(path).ok()?);
        let manifest: OfficeManifest = serde_json::from_reader(file).ok()?;
        let cutoff = manifest.neck_cutoff_y.div_ceil(2);
        if !(0.0..FRAME_SIZE as f32).contains(&manifest.face_anchor_x)
            || !(2..=FRAME_SIZE).contains(&manifest.neck_cutoff_y)
            || !manifest.paws.into_iter().all(PawSample::valid)
        {
            return None;
        }
        let bow_eyes = manifest.frames.map(|frame| frame.eyes);
        let eyes_visible = |eyes: Eyes| {
            eyes[0][0] < eyes[1][0]
                && eyes.into_iter().all(|[x, y]| {
                    (0.0..FRAME_SIZE as f32).contains(&x) && (0.0..(cutoff * 2) as f32).contains(&y)
                })
        };
        if !eyes_visible(manifest.upright_eyes) || !bow_eyes.into_iter().all(eyes_visible) {
            return None;
        }

        let bow_path = contained_file(path.parent()?, &manifest.bow_file)?;
        let decoder = PngDecoder::new(BufReader::new(File::open(bow_path).ok()?)).ok()?;
        let tile = FRAME_SIZE as u32;
        if decoder.dimensions() != (tile * BOW_STEPS as u32, tile) {
            return None;
        }
        let strip = DynamicImage::from_decoder(decoder).ok()?.into_rgba8();
        if !(0..BOW_STEPS).all(|index| {
            strip.rows().take(cutoff * 2).any(|row| {
                row.skip(index * FRAME_SIZE).take(FRAME_SIZE).any(|pixel| pixel.0[3] >= 92)
            })
        }) {
            return None;
        }

        Some(Self {
            strip,
            scene_scale: manifest.scene_scale
                .filter(|scale| (0.65..=1.0).contains(scale))
                .unwrap_or(1.0),
            face_u: manifest.face_anchor_x / FRAME_SIZE as f32,
            last_visible_row: cutoff,
            upright_eyes: manifest.upright_eyes,
            bow_eyes,
            paws: manifest.paws,
        })
    }
}

/// Resolve a package-relative file without following any link out of its resource directory.
pub fn contained_file(dir: &Path, reference: &str) -> Option<PathBuf> {
    let relative = Path::new(reference);
    relative.file_name()?;
    if relative.components().any(|component| {
        !matches!(component, Component::Normal(_) | Component::CurDir)
    }) {
        return None;
    }
    let dir = fs::canonicalize(dir).ok()?;
    let path = fs::canonicalize(dir.join(relative)).ok()?;
    (path.starts_with(&dir) && path.is_file()).then_some(path)
}
