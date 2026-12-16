//! Bounded decoding of the catalog's own previews. Never open an original here.
use super::PreviewMode;
use anyhow::{Result, ensure};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_EDGE: u32 = PreviewMode::Large.edge();
const MINI_EDGE: u32 = 12;

fn fit((width, height): (u32, u32), edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    let scale = |n: u32| ((n * edge.min(longest) + longest / 2) / longest).max(1);
    (scale(width), scale(height))
}

/// Return GPUI-ready BGRA pixels, plus the original preview dimensions.
fn read(path: &Path, edge: u32) -> Result<(RgbaImage, (u32, u32))> {
    let format = match path.extension().and_then(|ext| ext.to_str()) {
        Some("jpg") => ImageFormat::Jpeg,
        Some("png") => ImageFormat::Png,
        _ => anyhow::bail!("Unknown catalog preview format"),
    };
    let file = File::open(path)?;
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.len() <= MAX_BYTES);
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES);
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    reader.limits(limits);
    let decoder = reader.into_decoder()?;
    let source = decoder.dimensions();
    ensure!(source.0 > 0 && source.1 > 0 && source.0.max(source.1) <= MAX_EDGE);
    let output = fit(source, edge);
    #[cfg(target_os = "macos")]
    if format == ImageFormat::Jpeg
        && let Some(pixels) = crate::platform::decode_jpeg(&bytes, source, output)
    {
        return Ok((pixels, source));
    }
    let image = DynamicImage::from_decoder(decoder)?;
    let mut pixels = if source != output {
        image.thumbnail_exact(output.0, output.1)
    } else {
        image
    }
    .into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok((pixels, source))
}

/// Decode a saved thumbnail directly to BGRA for the rendering backend.
pub fn decode_preview(path: &Path, edge: u32) -> Result<RgbaImage> {
    Ok(read(path, edge)?.0)
}

// Two little-endian u16 dimensions followed by tightly packed BGRA. Fit using
// the original aspect ratio so narrow or panoramic images don't jump on swap.
#[derive(Clone, Debug)]
pub struct Miniature(Arc<[u8]>);

impl Miniature {
    pub(crate) fn create(path: &Path) -> Option<Self> {
        let (pixels, (w, h)) = read(path, MINI_EDGE).ok()?;
        let mut bytes = Vec::with_capacity(4 + pixels.len());
        bytes.extend((w as u16).to_le_bytes());
        bytes.extend((h as u16).to_le_bytes());
        bytes.extend_from_slice(&pixels);
        Some(Self(bytes.into()))
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let &[a, b, c, d, ..] = bytes else {
            return None;
        };
        let w = u16::from_le_bytes([a, b]) as u32;
        let h = u16::from_le_bytes([c, d]) as u32;
        if w == 0 || h == 0 || w.max(h) > MAX_EDGE {
            return None;
        }
        let (x, y) = fit((w, h), MINI_EDGE);
        (bytes.len() == 4 + (4 * x * y) as usize).then(|| Self(bytes.into()))
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn dimensions(&self) -> (u32, u32) {
        let b = &self.0;
        (
            u16::from_le_bytes([b[0], b[1]]) as u32,
            u16::from_le_bytes([b[2], b[3]]) as u32,
        )
    }

    pub fn bgra_pixels(&self) -> RgbaImage {
        let (w, h) = fit(self.dimensions(), MINI_EDGE);
        RgbaImage::from_raw(w, h, self.0[4..].to_vec()).unwrap()
    }
}
