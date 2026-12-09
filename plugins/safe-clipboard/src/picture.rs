use image::codecs::bmp::BmpDecoder;
use image::codecs::png::{CompressionType, FilterType, PngDecoder, PngEncoder};
use image::{DynamicImage, ImageDecoder, ImageEncoder, Limits, RgbaImage};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};

const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
pub(super) const MAX_PNG_BYTES: usize = 32 * 1024 * 1024;
pub(super) const MAX_DIB_BYTES: usize = (MAX_PIXELS as usize) * 4 + 1024 * 1024;
pub(super) const IMAGE_BUDGET: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipImage {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub(super) bytes: u64,
}

impl ClipImage {
    pub(super) fn valid(self) -> bool {
        valid_dimensions(self.width, self.height) && (1..=MAX_PNG_BYTES as u64).contains(&self.bytes)
    }

    pub(super) fn file(self, folder: &Path, thumbnail: bool) -> PathBuf {
        let suffix = if thumbnail { "-thumb.png" } else { ".png" };
        folder.join(format!("{:016x}{suffix}", self.id))
    }
}

pub(super) struct EncodedPicture {
    pub meta: ClipImage,
    pub png: Vec<u8>,
    pub thumbnail: Vec<u8>,
}

fn valid_dimensions(width: u32, height: u32) -> bool {
    (1..=MAX_SIDE).contains(&width)
        && (1..=MAX_SIDE).contains(&height)
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(96 * 1024 * 1024);
    limits
}

pub(super) fn decode_png(data: &[u8]) -> Option<RgbaImage> {
    if data.len() > MAX_PNG_BYTES {
        return None;
    }
    let decoder = PngDecoder::with_limits(Cursor::new(data), limits()).ok()?;
    let (width, height) = decoder.dimensions();
    if !valid_dimensions(width, height) {
        return None;
    }
    Some(DynamicImage::from_decoder(decoder).ok()?.into_rgba8())
}

pub(super) fn decode_dib(data: &[u8]) -> Option<RgbaImage> {
    let header = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
    let bitfields = data.get(16..20).is_some_and(|bytes| bytes == 3u32.to_le_bytes());
    let mut decoder = if matches!(header, 108 | 124) && bitfields {
        // For packed V4/V5 DIBs the masks are part of the header. Supply the pixel offset
        // explicitly because the decoder's headerless path adds another mask table.
        let palette = u32::from_le_bytes(data.get(32..36)?.try_into().ok()?);
        let offset = 14u32.checked_add(header)?.checked_add(palette.checked_mul(4)?)?;
        if offset as usize > data.len() + 14 { return None; }
        let len = u32::try_from(data.len() + 14).ok()?;
        let mut bmp = Vec::with_capacity(len as usize);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&len.to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&offset.to_le_bytes());
        bmp.extend_from_slice(data);
        BmpDecoder::new(Cursor::new(Cow::Owned(bmp))).ok()?
    } else {
        BmpDecoder::new_without_file_header(Cursor::new(Cow::Borrowed(data))).ok()?
    };
    let (width, height) = decoder.dimensions();
    if !valid_dimensions(width, height) {
        return None;
    }
    decoder.set_limits(limits()).ok()?;
    let mut rgba = DynamicImage::from_decoder(decoder).ok()?.into_rgba8();
    // Some screenshot tools put RGB in the bitmap and leave every alpha byte at zero.
    let explicit_alpha = matches!(header, 108 | 124) && bitfields
        && data.get(52..56).is_some_and(|mask| mask != [0; 4]);
    if !explicit_alpha && rgba.pixels().all(|pixel| pixel[3] == 0) {
        for pixel in rgba.pixels_mut() {
            pixel[3] = 255;
        }
    }
    Some(rgba)
}

fn encode_png(rgba: &RgbaImage) -> Option<Vec<u8>> {
    let mut buffer = Vec::new();
    PngEncoder::new_with_quality(&mut buffer, CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgba.as_raw(), rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(buffer)
}

pub(super) fn encode_picture(rgba: &RgbaImage) -> Option<EncodedPicture> {
    let (width, height) = rgba.dimensions();
    if !valid_dimensions(width, height) {
        return None;
    }
    let png = encode_png(rgba)?;
    if png.len() > MAX_PNG_BYTES {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (width, height, rgba.as_raw()).hash(&mut hasher);
    let meta = ClipImage { id: hasher.finish(), width, height, bytes: png.len() as u64 };
    let thumbnail = encode_png(&image::imageops::thumbnail(rgba, 112, 72))?;
    Some(EncodedPicture { meta, png, thumbnail })
}

#[cfg(windows)]
pub(super) fn encode_dib(rgba: &RgbaImage) -> Vec<u8> {
    // BITMAPV5HEADER with BGRA channel masks. A positive height supports apps that require bottom-up DIBs.
    let mut bytes = vec![0; 124];
    for (offset, value) in [
        (0, 124), (4, rgba.width()), (8, rgba.height()),
        (12, 1 | (32 << 16)), (16, 3), (20, rgba.as_raw().len() as u32),
        (40, 0x00ff_0000), (44, 0x0000_ff00), (48, 0x0000_00ff),
        (52, 0xff00_0000), (56, 0x7352_4742), (108, 4),
    ] {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes.reserve(rgba.as_raw().len());
    for row in rgba.as_raw().chunks_exact(rgba.width() as usize * 4).rev() {
        for pixel in row.as_chunks::<4>().0 {
            bytes.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn clipboard_picture_dib_round_trip_preserves_alpha_and_row_order() {
        let rgba = RgbaImage::from_raw(2, 2, vec![255, 0, 4, 255, 5, 65, 128, 0, 8, 2, 9, 127, 0, 1, 2, 255]).unwrap();
        assert_eq!(decode_dib(&encode_dib(&rgba)), Some(rgba));
        let transparent = RgbaImage::from_pixel(2, 2, image::Rgba([5, 65, 128, 0]));
        assert_eq!(decode_dib(&encode_dib(&transparent)), Some(transparent));
        assert!(decode_dib(&[0; 16]).is_none());
    }
}
